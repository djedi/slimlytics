use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Datelike, Timelike, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonymousIds {
    pub visitor_id: String,
    pub session_id: String,
}

fn digest_parts(secret: &[u8], parts: &[&[u8]]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC supports any key length");
    for part in parts {
        mac.update(part);
    }
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

/// Derives non-reversible IDs. Visitor salt rotates daily and session salt every 30 minutes.
pub fn derive_ids(
    secret: &[u8],
    site: &str,
    ip: &str,
    user_agent: &str,
    at: DateTime<Utc>,
) -> AnonymousIds {
    use std::io::Write;
    let mut day_buf = [0_u8; 16];
    let mut day_cursor = &mut day_buf[..];
    let _ = write!(
        day_cursor,
        "{:04}-{:02}-{:02}",
        at.year(),
        at.month(),
        at.day()
    );
    let day_len = 16 - day_cursor.len();
    let day = &day_buf[..day_len];

    let bucket = at.hour() * 2 + at.minute() / 30;
    let mut bucket_buf = [0_u8; 4];
    let mut bucket_cursor = &mut bucket_buf[..];
    let _ = write!(bucket_cursor, "{bucket}");
    let bucket_len = 4 - bucket_cursor.len();
    let bucket_bytes = &bucket_buf[..bucket_len];

    let visitor_id = digest_parts(
        secret,
        &[
            b"visitor|",
            day,
            b"|",
            site.as_bytes(),
            b"|",
            ip.as_bytes(),
            b"|",
            user_agent.as_bytes(),
        ],
    );
    let session_id = digest_parts(
        secret,
        &[
            b"session|",
            day,
            b"|",
            bucket_bytes,
            b"|",
            site.as_bytes(),
            b"|",
            ip.as_bytes(),
            b"|",
            user_agent.as_bytes(),
        ],
    );
    AnonymousIds {
        visitor_id,
        session_id,
    }
}
