//! Per-user organization of the All sites view: pinned sites and named portfolios (groups).
//! Everything is scoped to the caller; other users' pins and groups are never visible, and a
//! site can only be pinned or grouped while the caller is a member of it. Membership removal
//! cascades in the database, so a lost site silently drops out of pins and groups.
use super::*;

const MAX_NAME: usize = 80;
const MAX_GROUPS: i64 = 100;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/portfolio", get(get_portfolio))
        .route("/api/portfolios", post(create_group))
        .route(
            "/api/portfolios/{group_id}",
            axum::routing::patch(update_group).delete(delete_group),
        )
        .route(
            "/api/sites/{site_id}/favorite",
            axum::routing::put(pin).delete(unpin),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GroupInput {
    name: Option<String>,
    site_ids: Option<Vec<Uuid>>,
}

async fn get_portfolio(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    let favorites: Vec<Uuid> = sqlx::query_scalar(
        "SELECT site_id FROM site_favorites WHERE user_id=$1 ORDER BY created_at, site_id",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    let groups: Vec<(Uuid, String, Vec<Uuid>)> = sqlx::query_as(
        "SELECT p.id, p.name,
                COALESCE(array_agg(ps.site_id ORDER BY ps.site_id) FILTER (WHERE ps.site_id IS NOT NULL), '{}')
         FROM portfolios p LEFT JOIN portfolio_sites ps ON ps.portfolio_id=p.id
         WHERE p.user_id=$1
         GROUP BY p.id ORDER BY lower(p.name), p.id",
    )
    .bind(user)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!({
        "favorites": favorites,
        "groups": groups.into_iter().map(|(id, name, sites)| group_json(id, &name, &sites)).collect::<Vec<_>>(),
    })))
}

fn group_json(id: Uuid, name: &str, site_ids: &[Uuid]) -> Value {
    json!({"id": id, "name": name, "siteIds": site_ids})
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!(
            "portfolio name must be 1-{MAX_NAME} characters"
        )));
    }
    Ok(name.to_owned())
}

/// Deduplicates and confirms the caller is a member of every site; any unknown or foreign site
/// is reported as not found so a request never reveals which sites exist.
async fn member_sites(pool: &PgPool, user: Uuid, ids: &[Uuid]) -> Result<Vec<Uuid>, ApiError> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids.dedup();
    if ids.len() > 1000 {
        return Err(ApiError::BadRequest("too many sites".into()));
    }
    let found: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM site_memberships WHERE user_id=$1 AND site_id=ANY($2)",
    )
    .bind(user)
    .bind(&ids)
    .fetch_one(pool)
    .await?;
    if found != ids.len() as i64 {
        return Err(ApiError::NotFound);
    }
    Ok(ids)
}

async fn replace_sites(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    group: Uuid,
    user: Uuid,
    sites: &[Uuid],
) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM portfolio_sites WHERE portfolio_id=$1")
        .bind(group)
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "INSERT INTO portfolio_sites(portfolio_id,user_id,site_id) SELECT $1,$2,unnest($3::uuid[])",
    )
    .bind(group)
    .bind(user)
    .bind(sites)
    .execute(&mut **tx)
    .await
    .map_err(membership_error)?;
    Ok(())
}

async fn create_group(
    State(state): State<AppState>,
    caller: Caller,
    Json(input): Json<GroupInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let user = caller.user_id;
    let name = clean_name(input.name.as_deref().unwrap_or_default())?;
    let sites = member_sites(&state.pool, user, &input.site_ids.unwrap_or_default()).await?;
    let mut tx = state.pool.begin().await?;
    // Serialize quota checks for concurrent creates by this user only.
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM portfolios WHERE user_id=$1")
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_GROUPS {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_GROUPS} portfolios per user"
        )));
    }
    let id: Uuid =
        sqlx::query_scalar("INSERT INTO portfolios(user_id,name) VALUES($1,$2) RETURNING id")
            .bind(user)
            .bind(&name)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_conflict)?;
    replace_sites(&mut tx, id, user, &sites).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(group_json(id, &name, &sites))))
}

async fn update_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
    Json(input): Json<GroupInput>,
) -> Result<Json<Value>, ApiError> {
    let user = caller.user_id;
    let new_name = input.name.as_deref().map(clean_name).transpose()?;
    let new_sites = match &input.site_ids {
        Some(ids) => Some(member_sites(&state.pool, user, ids).await?),
        None => None,
    };
    let mut tx = state.pool.begin().await?;
    let name: String = sqlx::query_scalar(
        "UPDATE portfolios SET name=COALESCE($3,name) WHERE id=$1 AND user_id=$2 RETURNING name",
    )
    .bind(group)
    .bind(user)
    .bind(new_name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(map_conflict)?
    .ok_or(ApiError::NotFound)?;
    if let Some(sites) = &new_sites {
        replace_sites(&mut tx, group, user, sites).await?;
    }
    let sites: Vec<Uuid> = sqlx::query_scalar(
        "SELECT site_id FROM portfolio_sites WHERE portfolio_id=$1 ORDER BY site_id",
    )
    .bind(group)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(group_json(group, &name, &sites)))
}

async fn delete_group(
    State(state): State<AppState>,
    caller: Caller,
    Path(group): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let deleted = sqlx::query("DELETE FROM portfolios WHERE id=$1 AND user_id=$2")
        .bind(group)
        .bind(caller.user_id)
        .execute(&state.pool)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

// Membership may disappear between validation and the foreign key check.
fn membership_error(error: sqlx::Error) -> ApiError {
    if error
        .as_database_error()
        .is_some_and(|db| db.is_foreign_key_violation())
    {
        ApiError::NotFound
    } else {
        ApiError::Database(error)
    }
}

/// Pinning only needs read access: viewers organize their own dashboard too.
async fn pin(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    require_site(&state.pool, caller.user_id, site, false).await?;
    sqlx::query("INSERT INTO site_favorites(user_id,site_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(caller.user_id)
        .bind(site)
        .execute(&state.pool)
        .await
        .map_err(membership_error)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unpin(
    State(state): State<AppState>,
    caller: Caller,
    Path(site): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    // Idempotent and membership-free: unpinning a site you no longer see is harmless.
    sqlx::query("DELETE FROM site_favorites WHERE user_id=$1 AND site_id=$2")
        .bind(caller.user_id)
        .bind(site)
        .execute(&state.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
