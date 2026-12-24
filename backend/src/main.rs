use anyhow::{Context, Result};
use base64::Engine;
use slimlytics_backend::alerts::{deliver_due, evaluate_alerts, WebhookSender};
use slimlytics_backend::app::{deliver_briefings, enqueue_briefings};
use slimlytics_backend::bing_webmaster::{
    BingConfig, BingOAuthConfig, BING_API_BASE, BING_OAUTH_BASE,
};
use slimlytics_backend::briefings::{HttpSummarizer, SmtpConfig, SmtpMailer};
use slimlytics_backend::porkbun::{PorkbunConfig, PORKBUN_API_BASE};
use slimlytics_backend::search_console::SearchConsoleConfig;
use slimlytics_backend::{
    app::{app, refresh_connected_bing, refresh_connected_search_console, AppState},
    briefs::process_due_reports,
    enrichment::{AsnDb, GeoIp},
    maintenance::{
        classify_rapid_visitors, prune_auth_state, prune_expired_events, prune_heatmaps,
        prune_oauth_state, prune_stream_events, refresh_daily_rollups_with_cutoff,
    },
};
use sqlx::postgres::PgPoolOptions;

use std::{env, net::SocketAddr};
use tracing_subscriber::EnvFilter;

// Due selection and report dates must both stay behind the last committed refresh.
fn briefing_cutoff(
    now: chrono::DateTime<chrono::Utc>,
    refresh: chrono::DateTime<chrono::Utc>,
) -> chrono::DateTime<chrono::Utc> {
    now.min(refresh)
}

#[test]
fn midnight_schedule_waits_for_post_midnight_rollup() {
    let midnight = "2026-01-02T07:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    let before = midnight - chrono::Duration::minutes(3);
    let after = midnight + chrono::Duration::minutes(2);
    assert!(briefing_cutoff(after, before) < midnight);
    assert_eq!(briefing_cutoff(after, midnight), midnight);
    assert_eq!(briefing_cutoff(midnight, after), midnight);
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();
    let database_url = env::var("DATABASE_URL").context("DATABASE_URL is required")?;
    let jwt_secret = env::var("JWT_SECRET").context("JWT_SECRET is required")?;
    let identity_secret = env::var("VISITOR_HASH_SECRET")
        .or_else(|_| env::var("IDENTITY_SECRET"))
        .context("VISITOR_HASH_SECRET is required")?;
    let access_token_ttl_seconds: i64 = env::var("ACCESS_TOKEN_TTL_SECONDS")
        .unwrap_or_else(|_| "3600".into())
        .parse()
        .context("ACCESS_TOKEN_TTL_SECONDS must be an integer")?;
    if !(300..=604_800).contains(&access_token_ttl_seconds) {
        anyhow::bail!("ACCESS_TOKEN_TTL_SECONDS must be between 300 and 604800");
    }
    let trust_proxy = match env::var("TRUST_PROXY")
        .unwrap_or_else(|_| "false".into())
        .as_str()
    {
        "true" => true,
        "false" => false,
        _ => anyhow::bail!("TRUST_PROXY must be true or false"),
    };
    if jwt_secret.len() < 32 || identity_secret.len() < 32 {
        anyhow::bail!("secrets must be at least 32 bytes");
    }
    let max_connections: u32 = env::var("DB_MAX_CONNECTIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&v| (5..=100).contains(&v))
        .unwrap_or(25);
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .max_lifetime(std::time::Duration::from_secs(1800))
        .connect(&database_url)
        .await?;
    sqlx::migrate!("../migrations").run(&pool).await?;
    let maintenance_pool = pool.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let mut total = 0_u64;
            for _ in 0..100 {
                match prune_expired_events(&maintenance_pool, 10_000).await {
                    Ok(removed) => {
                        total += removed;
                        if removed < 10_000 {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                    Err(error) => {
                        tracing::error!(%error, "event retention pruning failed");
                        break;
                    }
                }
            }
            if total > 0 {
                tracing::info!(removed = total, "expired events pruned");
            }
            match prune_heatmaps(&maintenance_pool).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "expired heatmap counters pruned"),
                Err(error) => tracing::error!(%error, "heatmap retention pruning failed"),
            }
            match prune_oauth_state(&maintenance_pool).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "stale OAuth state pruned"),
                Err(error) => tracing::error!(%error, "OAuth state pruning failed"),
            }
            match prune_auth_state(&maintenance_pool).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "stale sign-in state pruned"),
                Err(error) => tracing::error!(%error, "sign-in state pruning failed"),
            }
            match prune_stream_events(&maintenance_pool, 2).await {
                Ok(0) => {}
                Ok(removed) => tracing::info!(removed, "old stream replay events pruned"),
                Err(error) => tracing::error!(%error, "stream replay event pruning failed"),
            }
        }
    });
    let rollup_pool = pool.clone();
    let (ready_tx, rollup_cutoff) = tokio::sync::watch::channel(None);
    tokio::spawn(async move {
        // Run full-history backfill as the first step of the rollup worker so deploys bind
        // immediately without overlapping the periodic rollup refreshes.
        match classify_rapid_visitors(&rollup_pool, 3660).await {
            Ok(0) => {}
            Ok(reclassified) => {
                tracing::info!(reclassified, "rapid-browsing events reclassified")
            }
            Err(error) => {
                tracing::error!(%error, "startup rapid-browsing classification failed")
            }
        }
        match refresh_daily_rollups_with_cutoff(&rollup_pool, 3660).await {
            Err(error) => tracing::error!(%error, "startup daily analytics rollup refresh failed"),
            Ok((_, cutoff)) => {
                ready_tx.send_replace(Some(cutoff));
            }
        }
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // First tick fires immediately; consume it so the periodic loop waits 5 minutes
        // after the startup backfill finishes.
        interval.tick().await;
        loop {
            interval.tick().await;
            // Two UTC days: collection accepts events up to 24 hours old. Rollups below
            // cover these days, so reclassified events leave the daily totals right away.
            if let Err(error) = classify_rapid_visitors(&rollup_pool, 2).await {
                tracing::error!(%error, "rapid-browsing classification failed");
            }
            // Retry the full backfill before allowing snapshots, including record history.
            let days = if ready_tx.receiver_count() == 0 || ready_tx.borrow().is_some() {
                8
            } else {
                3660
            };
            match refresh_daily_rollups_with_cutoff(&rollup_pool, days).await {
                Err(error) => tracing::error!(%error, "daily analytics rollup refresh failed"),
                Ok((_, cutoff)) => {
                    ready_tx.send_replace(Some(cutoff));
                }
            }
        }
    });
    let address: SocketAddr = env::var("SLIMLYTICS_BIND")
        .or_else(|_| env::var("BIND_ADDR"))
        .unwrap_or_else(|_| "0.0.0.0:3001".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, "Slimlytics API listening");
    let report_identity_secret = identity_secret.as_bytes().to_vec();
    let mut state = AppState::new(pool.clone(), jwt_secret, identity_secret.into_bytes())
        .with_access_token_ttl(access_token_ttl_seconds)
        .with_trust_proxy(trust_proxy)
        .with_public_url(
            &env::var("SLIMLYTICS_BASE_URL").unwrap_or_else(|_| "http://localhost:8080".into()),
        )?
        .with_revision(
            env::var("SLIMLYTICS_REVISION")
                .ok()
                .filter(|value| !value.is_empty())
                .as_deref(),
        )
        .context("SLIMLYTICS_REVISION must be a full git commit id")?;
    if let Some(path) = env::var("GEOIP_DATABASE_PATH")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        // Compose points at the default download location; a fresh checkout has no file yet,
        // so a missing file only disables enrichment. A present but unreadable file is fatal.
        if std::path::Path::new(&path).exists() {
            state = state.with_geoip(
                GeoIp::open(&path)
                    .with_context(|| format!("failed to open GeoIP database {path}"))?,
            );
            tracing::info!(%path, "GeoIP enrichment enabled");
        } else {
            tracing::warn!(%path, "GeoIP database not found; run `make geoip` to enable locations");
        }
    }
    if let Some(path) = env::var("GEOIP_ASN_DATABASE_PATH")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        // Optional like the city database: without it, hosting networks are not recognised.
        if std::path::Path::new(&path).exists() {
            state = state.with_asn(
                AsnDb::open(&path)
                    .with_context(|| format!("failed to open ASN database {path}"))?,
            );
            tracing::info!(%path, "hosting-network detection enabled");
        } else {
            tracing::warn!(%path, "ASN database not found; run `make geoip` to recognise hosting networks");
        }
    }
    let optional_env = |name| env::var(name).ok().filter(|value| !value.trim().is_empty());
    if optional_env("BILLING_ENABLED").is_some_and(|value| value == "true") {
        let stripe = match (
            optional_env("STRIPE_SECRET_KEY"),
            optional_env("STRIPE_WEBHOOK_SECRET"),
        ) {
            (Some(secret_key), Some(webhook_secret)) => {
                Some(slimlytics_backend::billing::StripeConfig {
                    secret_key,
                    webhook_secret,
                    api_base: optional_env("STRIPE_API_BASE")
                        .unwrap_or_else(|| "https://api.stripe.com".into()),
                })
            }
            (None, None) => None,
            _ => anyhow::bail!("set both STRIPE_SECRET_KEY and STRIPE_WEBHOOK_SECRET, or neither"),
        };
        let config = match optional_env("BILLING_PLANS_FILE") {
            Some(path) => {
                let json = std::fs::read_to_string(&path)
                    .with_context(|| format!("failed to read BILLING_PLANS_FILE {path}"))?;
                slimlytics_backend::billing::BillingConfig::from_json(&json, stripe)
            }
            None => slimlytics_backend::billing::BillingConfig::new(
                slimlytics_backend::billing::default_plans(),
                stripe,
            ),
        }
        .map_err(|error| anyhow::anyhow!(error))?;
        tracing::info!(
            plans = config.plans.len(),
            payments = config.stripe.is_some(),
            "billing enabled"
        );
        state = state.with_billing(config);
    }
    let google_client_id = optional_env("GOOGLE_CLIENT_ID");
    let google_client_secret = optional_env("GOOGLE_CLIENT_SECRET");
    let google_redirect_uri = optional_env("GOOGLE_REDIRECT_URI");
    let integration_key = optional_env("INTEGRATION_ENCRYPTION_KEY")
        .map(|key| -> anyhow::Result<[u8; 32]> {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(key)
                .context("INTEGRATION_ENCRYPTION_KEY must be base64")?;
            decoded
                .try_into()
                .map_err(|_| anyhow::anyhow!("INTEGRATION_ENCRYPTION_KEY must decode to 32 bytes"))
        })
        .transpose()?;
    // Bing Webmaster Tools works with per-site API keys, so the integration key alone enables it;
    // a registered Bing OAuth client adds one-click sign-in.
    let bing_oauth = match (
        optional_env("BING_CLIENT_ID"),
        optional_env("BING_CLIENT_SECRET"),
        optional_env("BING_REDIRECT_URI"),
    ) {
        (None, None, None) => None,
        (Some(client_id), Some(client_secret), Some(redirect_uri)) => Some(BingOAuthConfig {
            client_id,
            client_secret,
            redirect_uri,
            oauth_base: optional_env("BING_OAUTH_BASE").unwrap_or_else(|| BING_OAUTH_BASE.into()),
        }),
        _ => anyhow::bail!(
            "BING_CLIENT_ID, BING_CLIENT_SECRET, and BING_REDIRECT_URI must be configured together"
        ),
    };
    if bing_oauth.is_some() && integration_key.is_none() {
        anyhow::bail!("Bing OAuth needs INTEGRATION_ENCRYPTION_KEY to store refresh tokens");
    }
    if let Some(encryption_key) = integration_key {
        state = state.with_porkbun(PorkbunConfig {
            api_base: PORKBUN_API_BASE.into(),
            encryption_key,
        });
        state = state.with_bing(BingConfig {
            api_base: optional_env("BING_WEBMASTER_API_BASE")
                .unwrap_or_else(|| BING_API_BASE.into()),
            encryption_key,
            oauth: bing_oauth,
        });
    }
    match (
        google_client_id,
        google_client_secret,
        google_redirect_uri,
        integration_key,
    ) {
        (None, None, None, _) => {}
        (Some(client_id), Some(client_secret), Some(redirect_uri), Some(encryption_key)) => {
            let return_uri = format!(
                "{}/app",
                env::var("SLIMLYTICS_BASE_URL")
                    .unwrap_or_else(|_| "http://localhost:8080".into())
                    .trim_end_matches('/')
            );
            state = state.with_search_console(SearchConsoleConfig {
                client_id,
                client_secret,
                redirect_uri,
                return_uri,
                encryption_key,
            });
        }
        _ => anyhow::bail!(
            "GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET, and GOOGLE_REDIRECT_URI must be \
             configured together, along with INTEGRATION_ENCRYPTION_KEY"
        ),
    }
    let search_console_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(21_600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let (succeeded, failed) = refresh_connected_search_console(&search_console_state).await;
            if succeeded > 0 || failed > 0 {
                tracing::info!(
                    succeeded,
                    failed,
                    "scheduled Search Console refresh completed"
                );
            }
        }
    });
    let bing_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(21_600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let (succeeded, failed) = refresh_connected_bing(&bing_state).await;
            if succeeded > 0 || failed > 0 {
                tracing::info!(
                    succeeded,
                    failed,
                    "scheduled Bing Webmaster refresh completed"
                );
            }
        }
    });
    // Email briefings (#145): opt-in, only when SMTP is configured; AI summaries need their own
    // opt-in endpoint and receive aggregate figures only.
    let smtp = match env::var("SMTP_URL").ok().filter(|v| !v.trim().is_empty()) {
        Some(url) => Some(
            SmtpConfig::parse(
                &url,
                &env::var("EMAIL_FROM").context("EMAIL_FROM is required with SMTP_URL")?,
            )
            .map_err(anyhow::Error::msg)?,
        ),
        None => None,
    };
    let summarizer = match env::var("BRIEFING_AI_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
    {
        Some(url) => Some(
            HttpSummarizer::new(&url, env::var("BRIEFING_AI_TOKEN").ok())
                .map_err(anyhow::Error::msg)?,
        ),
        None => None,
    };
    state = state.with_briefing_features(smtp.clone(), summarizer.is_some());
    if let Some(config) = smtp {
        let briefing_state = state.clone();
        tokio::spawn(async move {
            let mailer = SmtpMailer { config };
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let refresh = *rollup_cutoff.borrow();
                if let Some(refresh) = refresh {
                    let cutoff = briefing_cutoff(chrono::Utc::now(), refresh);
                    match enqueue_briefings(&briefing_state, &summarizer, cutoff).await {
                        Ok(count) if count > 0 => tracing::info!(count, "briefings queued"),
                        Ok(_) => {}
                        Err(error) => tracing::error!(%error, "briefing scheduling failed"),
                    }
                }
                match deliver_briefings(&briefing_state, &mailer, chrono::Utc::now()).await {
                    Ok(summary) if summary != Default::default() => {
                        tracing::info!(?summary, "briefing emails processed")
                    }
                    Ok(_) => {}
                    Err(error) => tracing::error!(%error, "briefing delivery failed"),
                }
            }
        });
    }
    // Alerts: evaluate every five minutes, drain the notification queue every minute.
    let alert_pool = pool.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(300));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match evaluate_alerts(&alert_pool, chrono::Utc::now()).await {
                Ok(summary) if summary.triggered + summary.recovered > 0 => {
                    tracing::info!(?summary, "alert rules evaluated")
                }
                Ok(_) => {}
                Err(error) => tracing::error!(%error, "alert evaluation failed"),
            }
        }
    });
    let alert_pool = pool.clone();
    let alert_identity_secret = report_identity_secret.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match deliver_due(
                &alert_pool,
                &alert_identity_secret,
                &WebhookSender,
                chrono::Utc::now(),
            )
            .await
            {
                Ok(summary) if summary != Default::default() => {
                    tracing::info!(?summary, "alert notifications processed")
                }
                Ok(_) => {}
                Err(error) => tracing::error!(%error, "alert delivery failed"),
            }
        }
    });
    // Alert destinations (Slack, Discord, Telegram, signed webhooks): fan out and deliver.
    let destination_pool = pool.clone();
    let destination_identity_secret = report_identity_secret.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match slimlytics_backend::destinations::deliver_destinations(
                &destination_pool,
                &destination_identity_secret,
                &slimlytics_backend::destinations::HttpTransport,
                chrono::Utc::now(),
            )
            .await
            {
                Ok(summary) if summary != Default::default() => {
                    tracing::info!(?summary, "alert destinations processed")
                }
                Ok(_) => {}
                Err(error) => tracing::error!(%error, "alert destination delivery failed"),
            }
        }
    });
    let report_pool = pool;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match process_due_reports(&report_pool, &report_identity_secret).await {
                Ok(count) if count > 0 => tracing::info!(count, "scheduled reports processed"),
                Ok(_) => {}
                Err(error) => tracing::error!(%error, "scheduled report processing failed"),
            }
        }
    });
    axum::serve(
        listener,
        app(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
