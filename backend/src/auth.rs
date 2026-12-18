use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand::{rand_core::UnwrapErr, rngs::SysRng, Rng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("password operation failed")]
    Password,
    #[error("invalid token")]
    Token(#[from] jsonwebtoken::errors::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub exp: usize,
    pub iat: usize,
    /// The sign-in session this access token belongs to; revoking it revokes the token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<Uuid>,
}

pub fn hash_password(password: &str) -> Result<String, AuthError> {
    // Argon2id v19 with the crate defaults (m=19456, t=2, p=1) and a random 16-byte salt from
    // the OS RNG, encoded as a PHC string: the same parameters and format as stored hashes.
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|value| value.to_string())
        .map_err(|_| AuthError::Password)
}

pub fn verify_password(password: &str, encoded: &str) -> Result<bool, AuthError> {
    let parsed = PasswordHash::new(encoded).map_err(|_| AuthError::Password)?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

static PASSWORD_SEMAPHORE: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| {
        let permits = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);
        tokio::sync::Semaphore::new(permits)
    });

pub async fn hash_password_async(password: String) -> Result<String, AuthError> {
    let _permit = PASSWORD_SEMAPHORE
        .acquire()
        .await
        .map_err(|_| AuthError::Password)?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|_| AuthError::Password)?
}

pub async fn verify_password_async(password: String, encoded: String) -> Result<bool, AuthError> {
    let _permit = PASSWORD_SEMAPHORE
        .acquire()
        .await
        .map_err(|_| AuthError::Password)?;
    tokio::task::spawn_blocking(move || verify_password(&password, &encoded))
        .await
        .map_err(|_| AuthError::Password)?
}

pub fn issue_token(user_id: Uuid, secret: &str, ttl_seconds: i64) -> Result<String, AuthError> {
    sign(user_id, None, secret, ttl_seconds)
}

/// A short-lived access token bound to a revocable sign-in session.
pub fn issue_session_token(
    user_id: Uuid,
    session_id: Uuid,
    secret: &str,
    ttl_seconds: i64,
) -> Result<String, AuthError> {
    sign(user_id, Some(session_id), secret, ttl_seconds)
}

fn sign(
    user_id: Uuid,
    sid: Option<Uuid>,
    secret: &str,
    ttl_seconds: i64,
) -> Result<String, AuthError> {
    let now = Utc::now().timestamp();
    Ok(encode(
        &Header::default(),
        &Claims {
            sub: user_id,
            iat: now as usize,
            exp: (now + ttl_seconds) as usize,
            sid,
        },
        &EncodingKey::from_secret(secret.as_bytes())?,
    )?)
}

pub fn verify_token(token: &str, secret: &str) -> Result<Claims, AuthError> {
    Ok(decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes())?,
        &Validation::default(),
    )?
    .claims)
}

pub fn generate_api_token() -> String {
    let mut bytes = [0_u8; 32];
    UnwrapErr(SysRng).fill_bytes(&mut bytes);
    format!("slyt_{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// An opaque refresh token. Only its SHA-256 hash (see [`hash_api_token`]) is stored.
pub fn generate_refresh_token() -> String {
    let mut bytes = [0_u8; 32];
    UnwrapErr(SysRng).fill_bytes(&mut bytes);
    format!("slrt_{}", URL_SAFE_NO_PAD.encode(bytes))
}

pub fn hash_api_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}
