//! First-party revenue attribution: the authenticated, idempotent conversion webhook, the
//! per-site opt-in, and visitors, customers, conversions, net revenue and revenue per visitor
//! by channel, kept separate per currency. Validation and the channel taxonomy live in
//! `crate::revenue`.
use super::*;
use crate::revenue::{
    channel, customer_hash, validate_conversion, ConversionInput, ValidatedConversion, CHANNELS,
    UNKNOWN_CHANNEL,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

const LIMITS: &[&str] = &[
    "Attribution credits the landing source of the visitor's most recent session on this site before the conversion. Visitor IDs rotate daily, so conversions on a later day than the visit are unknown.",
    "Refunds count on the day they are reported and reduce the channel of the sale they refund.",
    "Currencies are never converted or summed together.",
    "Visitors are counted from recorded page views; the unknown channel has no visitors, so it has no revenue per visitor.",
];

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/conversions", post(record_conversion))
        .route(
            "/api/sites/{site_id}/revenue-attribution",
            get(report).put(set_enabled),
        )
}

fn payload_hash(c: &ValidatedConversion, explicit_time: bool, customer: Option<&str>) -> String {
    let mut h = Sha256::new();
    let time = explicit_time.then(|| c.occurred_at.to_rfc3339());
    h.update(
        json!([
            c.kind,
            c.event_name,
            format!("{:.4}", c.amount),
            c.currency,
            time,
            customer,
            c.refund_of
        ])
        .to_string(),
    );
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

async fn record_conversion(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let key = headers
        .get("x-slimlytics-server-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or(ApiError::Unauthorized)?;
    let (site, enabled): (Uuid, bool) =
        sqlx::query_as("SELECT id,revenue_attribution FROM sites WHERE server_write_key=$1")
            .bind(key)
            .fetch_optional(&s.pool)
            .await?
            .ok_or(ApiError::Unauthorized)?;
    if !s.limiter.check(&format!("conversion:{site}:{}", peer.ip())) {
        return Err(ApiError::RateLimited);
    }
    let input: ConversionInput = serde_json::from_value(body)
        .map_err(|e| ApiError::BadRequest(format!("invalid conversion: {e}")))?;
    let mut tx = s.pool.begin().await?;
    let outcome = record(&mut tx, &s, site, enabled, input, Source::Direct).await?;
    tx.commit().await?;
    Ok(match outcome {
        Outcome::Created { id, channel } => (
            StatusCode::CREATED,
            Json(json!({"id": id, "duplicate": false, "channel": channel})),
        )
            .into_response(),
        Outcome::Duplicate { id, channel } => (
            StatusCode::OK,
            Json(json!({"id": id, "duplicate": true, "channel": channel})),
        )
            .into_response(),
        Outcome::Conflict => (
            StatusCode::CONFLICT,
            Json(json!({"error": "idempotencyKey was already used for a different conversion"})),
        )
            .into_response(),
        Outcome::UnknownSale => {
            return Err(ApiError::BadRequest(
                "refundOf does not match a recorded conversion".into(),
            ))
        }
    })
}

/// The result of recording through the shared pipeline.
#[derive(Debug)]
pub(super) enum Outcome {
    Created {
        id: Uuid,
        channel: String,
    },
    Duplicate {
        id: Uuid,
        channel: String,
    },
    /// The idempotency key was used for a different payload.
    Conflict,
    /// A refund whose sale has not been recorded (yet).
    UnknownSale,
}

pub(super) enum Source {
    Direct,
    /// A signed billing-provider adapter (Stripe, Paddle).
    Provider {
        sandbox: bool,
        mutable_timestamp: bool,
    },
}

/// Validates and records a conversion or refund for `site`: idempotency, refund rules and
/// opt-in first-party attribution. Shared by the conversion webhook and provider adapters.
pub(super) async fn record(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    s: &AppState,
    site: Uuid,
    enabled: bool,
    input: ConversionInput,
    source: Source,
) -> Result<Outcome, ApiError> {
    let sandbox = matches!(source, Source::Provider { sandbox: true, .. });
    // Later approved Paddle updates can advance updated_at. Keep the first
    // reporting timestamp, but still compare amount, currency and sale identity.
    let explicit_time = input.occurred_at.is_some()
        && !matches!(
            source,
            Source::Provider {
                mutable_timestamp: true,
                ..
            }
        );
    let mut c = validate_conversion(input, Utc::now())
        .map_err(|message| ApiError::BadRequest(message.into()))?;
    let site_str = site.to_string();
    let customer = c
        .customer_id
        .as_deref()
        .map(|id| customer_hash(&s.identity_secret, &site_str, id));
    let hash = payload_hash(&c, explicit_time, customer.as_deref());

    if let Some(response) = existing(tx, site, &c.idempotency_key, &hash).await? {
        return Ok(response);
    }
    let (event_name, visitor, channel_name, customer, refund_of) = if let Some(of) = &c.refund_of {
        // Lock the sale so concurrent refunds cannot together exceed it.
        let sale: Option<SaleRow> = sqlx::query_as(
            "SELECT id,event_name,trim(currency),visitor_id,channel,customer_hash,occurred_at
                 FROM revenue_conversions
                 WHERE site_id=$1 AND idempotency_key=$2 AND kind='conversion' AND sandbox=$3 FOR UPDATE",
        )
        .bind(site)
        .bind(of)
        .bind(sandbox)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((id, event_name, currency, visitor, channel_name, sale_customer, sold_at)) = sale
        else {
            return Ok(Outcome::UnknownSale);
        };
        // A duplicate may have committed while we waited for the sale lock.
        if let Some(response) = existing(tx, site, &c.idempotency_key, &hash).await? {
            return Ok(response);
        }
        // A signed refund can predate the provider's sale notification for its payment.
        // Preserve the original timestamp in the retry hash, not the reporting floor.
        if matches!(source, Source::Provider { .. }) {
            c.occurred_at = c.occurred_at.max(sold_at);
        } else if c.occurred_at < sold_at {
            return Err(ApiError::BadRequest(
                "refund cannot precede the conversion".into(),
            ));
        }
        if currency != c.currency {
            return Err(ApiError::BadRequest(
                "refund currency must match the conversion".into(),
            ));
        }
        // Compared in numeric so rounding matches what is stored.
        let exceeds: bool = sqlx::query_scalar(
            "SELECT COALESCE(sum(r.amount),0) + round($2::float8::numeric,4)
                 > (SELECT amount FROM revenue_conversions WHERE id=$1)
             FROM revenue_conversions r WHERE r.refund_of=$1",
        )
        .bind(id)
        .bind(c.amount)
        .fetch_one(&mut **tx)
        .await?;
        if exceeds {
            return Err(ApiError::BadRequest(
                "refunds would exceed the conversion amount".into(),
            ));
        }
        (
            event_name,
            visitor,
            channel_name,
            customer.or(sale_customer),
            Some(id),
        )
    } else {
        let mut visitor = None;
        let mut channel_name = UNKNOWN_CHANNEL.to_owned();
        if let (true, Some((ip, ua))) = (enabled, &c.client) {
            let id = derive_ids(
                &s.identity_secret,
                &site_str,
                &ip.to_string(),
                ua,
                c.occurred_at,
            )
            .visitor_id;
            let landing: Option<(Option<String>, Option<String>)> = sqlx::query_as(
                "WITH s AS (
                   SELECT session_id FROM events
                   WHERE site_id=$1 AND visitor_id=$2 AND traffic_class='human'
                     AND event_name='pageview' AND occurred_at <= $3
                   ORDER BY occurred_at DESC, id DESC LIMIT 1)
                 SELECT e.referrer_host, e.utm_source FROM events e JOIN s USING(session_id)
                 WHERE e.site_id=$1 AND e.visitor_id=$2 AND e.traffic_class='human' AND e.event_name='pageview'
                 ORDER BY e.occurred_at, e.id LIMIT 1",
            )
            .bind(site)
            .bind(&id)
            .bind(c.occurred_at)
            .fetch_optional(&mut **tx)
            .await?;
            if let Some((host, source)) = landing {
                channel_name = channel(host.as_deref(), source.as_deref()).to_owned();
                visitor = Some(id);
            }
        }
        (c.event_name.clone(), visitor, channel_name, customer, None)
    };
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO revenue_conversions(site_id,idempotency_key,kind,event_name,amount,currency,
           occurred_at,customer_hash,visitor_id,channel,refund_of,payload_hash,sandbox)
         VALUES($1,$2,$3,$4,$5::float8::numeric,$6,$7,$8,$9,$10,$11,$12,$13)
         ON CONFLICT(site_id,idempotency_key) DO NOTHING RETURNING id",
    )
    .bind(site)
    .bind(&c.idempotency_key)
    .bind(c.kind)
    .bind(&event_name)
    .bind(c.amount)
    .bind(&c.currency)
    .bind(c.occurred_at)
    .bind(&customer)
    .bind(&visitor)
    .bind(&channel_name)
    .bind(refund_of)
    .bind(&hash)
    .bind(sandbox)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(id) = id else {
        // A concurrent retry won the insert.
        return existing(tx, site, &c.idempotency_key, &hash)
            .await?
            .ok_or(ApiError::Internal);
    };
    Ok(Outcome::Created {
        id,
        channel: channel_name,
    })
}

async fn existing(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    site: Uuid,
    key: &str,
    hash: &str,
) -> Result<Option<Outcome>, ApiError> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id,channel,payload_hash FROM revenue_conversions WHERE site_id=$1 AND idempotency_key=$2",
    )
    .bind(site)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|(id, channel, stored)| {
        if stored == hash {
            Outcome::Duplicate { id, channel }
        } else {
            Outcome::Conflict
        }
    }))
}

#[derive(Deserialize)]
struct Toggle {
    enabled: bool,
}

async fn set_enabled(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Json(body): Json<Toggle>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, true).await?;
    sqlx::query("UPDATE sites SET revenue_attribution=$2 WHERE id=$1")
        .bind(site)
        .bind(body.enabled)
        .execute(&s.pool)
        .await?;
    Ok(Json(json!({"enabled": body.enabled})))
}

#[derive(Deserialize)]
struct RangeQuery {
    from: NaiveDate,
    to: NaiveDate,
}

#[derive(Default)]
struct Row {
    visitors: Option<i64>,
    customers: i64,
    conversions: i64,
    gross: f64,
    refunds: f64,
}

impl Row {
    fn json(&self, channel_name: &str) -> Value {
        let net = round(self.gross - self.refunds);
        json!({
            "channel": channel_name,
            "visitors": self.visitors,
            "customers": self.customers,
            "conversions": self.conversions,
            "grossRevenue": round(self.gross),
            "refunds": round(self.refunds),
            "netRevenue": net,
            "revenuePerVisitor": self.visitors.filter(|v| *v > 0).map(|v| round(net / v as f64)),
        })
    }
}

fn round(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

/// id, event name, currency, visitor, channel, customer hash and time of a refunded sale.
type SaleRow = (
    Uuid,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    chrono::DateTime<Utc>,
);
type ConversionRow = (String, String, String, i64, i64, f64, f64);

async fn report(
    State(s): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(site): Path<Uuid>,
    Query(q): Query<RangeQuery>,
) -> Result<Json<Value>, ApiError> {
    require_site(&s.pool, u, site, false).await?;
    let ((start, end, _), _) = bounds(&s.pool, site, q.from, q.to).await?;
    let (enabled, can_edit): (bool, bool) = sqlx::query_as(
        "SELECT s.revenue_attribution, m.role::text <> 'viewer'
         FROM sites s JOIN site_memberships m ON m.site_id=s.id AND m.user_id=$2 WHERE s.id=$1",
    )
    .bind(site)
    .bind(u)
    .fetch_one(&s.pool)
    .await?;
    // Visitor IDs rotate at UTC midnight. Include the partial UTC day before the
    // local range for landing selection, then exclude sessions inactive in range.
    let visitors_fut = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
        "SELECT visitor_id, referrer_host, utm_source FROM (
           SELECT DISTINCT ON (visitor_id, session_id) visitor_id, referrer_host, utm_source,
                  max(occurred_at) OVER (PARTITION BY visitor_id, session_id) AS last_view
           FROM events
           WHERE site_id=$1 AND occurred_at >= date_trunc('day', $2::timestamptz, 'UTC') AND occurred_at < $3
             AND traffic_class='human' AND event_name='pageview'
           ORDER BY visitor_id, session_id, occurred_at, id) landings
         WHERE last_view >= $2 ORDER BY visitor_id",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .fetch(&s.pool);
    // Ordered stream: retain only one visitor's channels, even on large sites.
    let mut landings = visitors_fut;
    let mut previous = None;
    let mut seen = HashSet::new();
    let mut by_channel = HashMap::new();
    let mut visitors = 0_i64;
    while let Some(landing) = landings.next().await {
        let (visitor, host, source) = landing?;
        if previous.as_ref() != Some(&visitor) {
            visitors += 1;
            previous = Some(visitor);
            seen.clear();
        }
        let name = channel(host.as_deref(), source.as_deref());
        if seen.insert(name) {
            *by_channel.entry(name).or_insert(0_i64) += 1;
        }
    }
    // Channel rows, then a per-currency total (channel '*') so customers are not double counted.
    let conversions_fut = sqlx::query_as::<_, ConversionRow>(
        "SELECT trim(currency), COALESCE(channel,'*'), COALESCE(event_name,'*'),
           count(*) FILTER (WHERE kind='conversion'),
           count(DISTINCT COALESCE(customer_hash, visitor_id, id::text)) FILTER (WHERE kind='conversion'),
           COALESCE(sum(amount) FILTER (WHERE kind='conversion'),0)::float8,
           COALESCE(sum(amount) FILTER (WHERE kind='refund'),0)::float8
         FROM revenue_conversions
         WHERE site_id=$1 AND occurred_at >= $2 AND occurred_at < $3
           AND NOT sandbox
         GROUP BY GROUPING SETS ((currency, channel), (currency), (currency, event_name))",
    )
    .bind(site)
    .bind(start)
    .bind(end)
    .fetch_all(&s.pool);
    let goals_fut = sqlx::query_as::<_, (String, String)>(
        "SELECT DISTINCT ON (event_name) event_name, name FROM goals WHERE site_id=$1 AND path_pattern IS NULL ORDER BY event_name, name",
    )
    .bind(site)
    .fetch_all(&s.pool);
    let (conversion_rows, goals) = tokio::try_join!(conversions_fut, goals_fut)?;
    let goals: HashMap<String, String> = goals.into_iter().collect();

    let visitors_for = |name: &str| -> Option<i64> {
        (name != UNKNOWN_CHANNEL).then(|| by_channel.get(name).copied().unwrap_or_default())
    };

    type CurrencyRows = (BTreeMap<String, Row>, Row, Vec<Value>);
    let mut currencies: BTreeMap<String, CurrencyRows> = BTreeMap::new();
    for (currency, channel_name, event_name, conversions, customers, gross, refunds) in
        conversion_rows
    {
        let entry = currencies.entry(currency).or_default();
        let row = Row {
            visitors: None,
            customers,
            conversions,
            gross,
            refunds,
        };
        match (channel_name.as_str(), event_name.as_str()) {
            ("*", "*") => entry.1 = row,
            ("*", name) => entry.2.push(json!({
                "eventName": name,
                "goal": goals.get(name),
                "conversions": conversions,
                "netRevenue": round(gross - refunds),
            })),
            (name, _) => {
                entry.0.insert(name.to_owned(), row);
            }
        }
    }
    let by_currency: Vec<Value> = currencies
        .iter_mut()
        .map(|(currency, (channels, total, events))| {
            total.visitors = Some(visitors);
            let rows: Vec<Value> = CHANNELS
                .iter()
                .map(|name| {
                    let mut row = channels.remove(*name).unwrap_or_default();
                    row.visitors = visitors_for(name);
                    row.json(name)
                })
                .collect();
            let mut total = total.json("all");
            if let Some(object) = total.as_object_mut() {
                object.remove("channel");
            }
            json!({"currency": currency, "channels": rows, "total": total, "events": events})
        })
        .collect();

    Ok(Json(json!({
        "from": q.from,
        "to": q.to,
        "enabled": enabled,
        "canEdit": can_edit,
        "visitors": visitors,
        "currencies": currencies.keys().collect::<Vec<_>>(),
        "byCurrency": by_currency,
        "limits": LIMITS,
    })))
}
