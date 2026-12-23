//! Portfolio branding for white-label client reports (#161). A brand belongs to one portfolio of
//! one user. It reaches a client only through a share link on a site in that portfolio, or a
//! report about that portfolio; both conditions are rechecked whenever they are read. Pure rules
//! live in `crate::branding`; branded emails reuse the briefing outbox in `app/briefings.rs`.
use super::*;
use crate::branding::{
    clean_brand_text, data_url, sanitize_logo, template, EmailBrand, DEFAULT_TEMPLATE,
    MAX_DISPLAY_NAME, MAX_FOOTER, MAX_LOGO_BYTES,
};
use axum::{body::Bytes, extract::DefaultBodyLimit};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/portfolios/{group_id}/brand",
            get(get_brand).put(save_brand).delete(delete_brand),
        )
        .route(
            "/api/portfolios/{group_id}/brand/logo",
            put(save_logo)
                .delete(delete_logo)
                // One byte over the limit still reaches the handler for a helpful message.
                .layer(DefaultBodyLimit::max(MAX_LOGO_BYTES + 1)),
        )
}

#[derive(sqlx::FromRow)]
pub(super) struct Brand {
    pub revision: Uuid,
    pub display_name: String,
    pub accent_color: Option<String>,
    pub footer: String,
    pub attribution: bool,
    pub template: String,
    pub logo_type: Option<String>,
    pub logo: Option<Vec<u8>>,
}

const BRAND_COLUMNS: &str =
    "b.revision,b.display_name,b.accent_color,b.footer,b.attribution,b.template,b.logo_type,b.logo";

impl Brand {
    pub fn logo_url(&self) -> Option<String> {
        self.logo_type
            .as_ref()
            .zip(self.logo.as_ref())
            .map(|(kind, body)| data_url(kind, body))
    }

    fn owner_json(&self) -> Value {
        json!({
            "displayName": self.display_name,
            "accentColor": self.accent_color,
            "footer": self.footer,
            "attribution": self.attribution,
            "template": self.template,
            "logo": self.logo_url(),
        })
    }

    /// What an anonymous reader of a branded link sees. No portfolio name or IDs.
    pub fn public_json(&self) -> Value {
        json!({
            "name": self.display_name,
            "accentColor": self.accent_color,
            "footer": self.footer,
            "logo": self.logo_url(),
        })
    }

    pub fn email(&self) -> EmailBrand {
        EmailBrand {
            name: self.display_name.clone(),
            accent: self.accent_color.clone(),
            footer: self.footer.clone(),
            attribution: self.attribution,
            // The database only holds known templates; the narrowest is the safe fallback.
            template: template(&self.template).unwrap_or(&crate::branding::TEMPLATES[0]),
            logo: self.logo.is_some(),
        }
    }
}

pub(super) async fn require_group(pool: &PgPool, user: Uuid, group: Uuid) -> Result<(), ApiError> {
    let owned: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT FROM portfolios WHERE id=$1 AND user_id=$2)")
            .bind(group)
            .bind(user)
            .fetch_one(pool)
            .await?;
    if owned {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

pub(super) async fn fetch_brand(
    pool: &PgPool,
    user: Uuid,
    group: Uuid,
) -> Result<Option<Brand>, ApiError> {
    Ok(sqlx::query_as(&format!(
        "SELECT {BRAND_COLUMNS} FROM portfolio_brands b WHERE b.portfolio_id=$1 AND b.user_id=$2"
    ))
    .bind(group)
    .bind(user)
    .fetch_optional(pool)
    .await?)
}

/// The brand a share link shows: only while its site is in that portfolio and the brand's owner
/// still manages the site.
pub(super) async fn brand_for_link(
    pool: &mut sqlx::PgConnection,
    link: Uuid,
) -> Result<Option<Brand>, ApiError> {
    Ok(sqlx::query_as(&format!(
        "SELECT {BRAND_COLUMNS} FROM share_links l
         JOIN portfolio_brands b ON b.portfolio_id=l.portfolio_id
         JOIN portfolio_sites ps ON ps.portfolio_id=b.portfolio_id AND ps.site_id=l.site_id
         JOIN site_memberships m ON m.site_id=l.site_id AND m.user_id=b.user_id
           AND m.role IN ('owner','admin')
         WHERE l.id=$1"
    ))
    .bind(link)
    .fetch_optional(pool)
    .await?)
}

async fn get_brand(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_group(&state.pool, caller.user_id, group).await?;
    let brand = fetch_brand(&state.pool, caller.user_id, group).await?;
    Ok(Json(
        json!({"brand": brand.map(|brand| brand.owner_json())}),
    ))
}

/// Omitted fields keep their value; an empty color or footer clears it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrandInput {
    display_name: Option<String>,
    accent_color: Option<String>,
    footer: Option<String>,
    attribution: Option<bool>,
    template: Option<String>,
}

async fn save_brand(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
    Json(input): Json<BrandInput>,
) -> Result<Json<Value>, ApiError> {
    let mut tx = state.pool.begin().await?;
    // Serialize saves for one portfolio, including the first.
    sqlx::query("SELECT id FROM portfolios WHERE id=$1 AND user_id=$2 FOR NO KEY UPDATE")
        .bind(group)
        .bind(caller.user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let existing: Option<Brand> = sqlx::query_as(&format!(
        "SELECT {BRAND_COLUMNS} FROM portfolio_brands b WHERE b.portfolio_id=$1"
    ))
    .bind(group)
    .fetch_optional(&mut *tx)
    .await?;
    let e = existing.as_ref();
    let display_name = match &input.display_name {
        Some(name) => {
            clean_brand_text(name, MAX_DISPLAY_NAME, "displayName").map_err(ApiError::BadRequest)?
        }
        None => e.map(|b| b.display_name.clone()).unwrap_or_default(),
    };
    if display_name.is_empty() {
        return Err(ApiError::BadRequest("displayName is required".into()));
    }
    let accent_color = match input.accent_color {
        Some(color) => normalize_color(Some(color)).map_err(|m| ApiError::BadRequest(m.into()))?,
        None => e.and_then(|b| b.accent_color.clone()),
    };
    let footer = match &input.footer {
        Some(footer) => {
            clean_brand_text(footer, MAX_FOOTER, "footer").map_err(ApiError::BadRequest)?
        }
        None => e.map(|b| b.footer.clone()).unwrap_or_default(),
    };
    let key = input
        .template
        .or(e.map(|b| b.template.clone()))
        .unwrap_or_else(|| DEFAULT_TEMPLATE.into());
    let chosen = template(&key).ok_or_else(|| {
        ApiError::BadRequest("template must be overview, acquisition or full".into())
    })?;
    let brand: Brand = sqlx::query_as(&format!(
        "INSERT INTO portfolio_brands AS b
           (portfolio_id,user_id,display_name,accent_color,footer,attribution,template)
         VALUES($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT (portfolio_id) DO UPDATE SET display_name=EXCLUDED.display_name,
           accent_color=EXCLUDED.accent_color,footer=EXCLUDED.footer,
           attribution=EXCLUDED.attribution,template=EXCLUDED.template,revision=gen_random_uuid(),updated_at=now()
         RETURNING {BRAND_COLUMNS}"
    ))
    .bind(group)
    .bind(caller.user_id)
    .bind(&display_name)
    .bind(&accent_color)
    .bind(&footer)
    .bind(
        input
            .attribution
            .or(e.map(|b| b.attribution))
            .unwrap_or(true),
    )
    .bind(chosen.key)
    .fetch_one(&mut *tx)
    .await?;
    // Published links never show more than the template. Their stored metrics are narrowed, so
    // neither widening the template later nor detaching the branding can expose them again.
    let allowed: Vec<String> = chosen.metrics.iter().map(|m| (*m).to_owned()).collect();
    let emptied: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM share_links WHERE portfolio_id=$1 AND NOT metrics && $2
           AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(group)
    .bind(&allowed)
    .fetch_one(&mut *tx)
    .await?;
    if emptied > 0 {
        return Err(ApiError::BadRequest(format!(
            "{emptied} active share link(s) would show nothing with this template; revoke or change them first"
        )));
    }
    sqlx::query(
        "UPDATE share_links SET updated_at=clock_timestamp(),metrics=ARRAY(
           SELECT m FROM unnest(metrics) WITH ORDINALITY AS t(m,n) WHERE m=ANY($2) ORDER BY n)
         WHERE portfolio_id=$1 AND metrics && $2 AND NOT metrics <@ $2",
    )
    .bind(group)
    .bind(&allowed)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(brand.owner_json()))
}

/// Unbrands the portfolio's links and removes its client reports (by foreign key).
async fn delete_brand(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_group(&state.pool, caller.user_id, group).await?;
    sqlx::query("DELETE FROM portfolio_brands WHERE portfolio_id=$1 AND user_id=$2")
        .bind(group)
        .bind(caller.user_id)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The request body is the image itself; its declared type and name are ignored.
async fn save_logo(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    require_group(&state.pool, caller.user_id, group).await?;
    let logo = sanitize_logo(&body).map_err(ApiError::BadRequest)?;
    store_logo(
        &state.pool,
        caller.user_id,
        group,
        Some((logo.content_type, logo.body)),
    )
    .await
}

async fn delete_logo(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    require_group(&state.pool, caller.user_id, group).await?;
    store_logo(&state.pool, caller.user_id, group, None).await
}

async fn store_logo(
    pool: &PgPool,
    user: Uuid,
    group: Uuid,
    logo: Option<(&str, Vec<u8>)>,
) -> Result<Json<Value>, ApiError> {
    let (kind, body) = logo.unzip();
    let brand: Brand = sqlx::query_as(&format!(
        "UPDATE portfolio_brands b SET logo_type=$3,logo=$4,revision=gen_random_uuid(),updated_at=now()
         WHERE b.portfolio_id=$1 AND b.user_id=$2 RETURNING {BRAND_COLUMNS}"
    ))
    .bind(group)
    .bind(user)
    .bind(kind)
    .bind(body)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::BadRequest("save the branding before adding a logo".into()))?;
    Ok(Json(brand.owner_json()))
}
