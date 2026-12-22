use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{redirect::Policy, StatusCode};
use serde_json::Value;
use sha2::Sha256;
use std::{
    net::IpAddr,
    time::{Duration, SystemTime},
};
use url::Url;

pub fn validate_webhook_url(value: &str) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "invalid webhookUrl")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return Err(
            "webhookUrl must be an HTTPS URL on port 443 without credentials or a fragment",
        );
    }
    let host = url.host_str().expect("checked host");
    // `host_str` keeps IPv6 brackets, so classify literal addresses from the parsed host.
    let literal = match url.host() {
        Some(url::Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
        _ => None,
    };
    let host_lower = host.to_ascii_lowercase();
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || literal.is_some_and(|ip| !is_public_ip(ip))
    {
        return Err("webhookUrl must use a public host");
    }
    Ok(url)
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let first = ip.segments()[0];
            !(ip.is_unspecified()
                || ip.is_loopback()
                || ip.is_multicast()
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80
                || (first == 0x2001 && ip.segments()[1] == 0x0db8))
        }
    }
}

pub fn signing_secret(identity_secret: &[u8], subscription_id: uuid::Uuid) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(identity_secret).expect("valid HMAC key");
    mac.update(b"slimlytics-report-webhook|");
    mac.update(subscription_id.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

fn retry_delay(value: &str, now: SystemTime) -> Option<u64> {
    let value = value.trim();
    if let Ok(seconds) = value.parse() {
        return Some(seconds);
    }
    let delay = httpdate::parse_http_date(value)
        .ok()?
        .duration_since(now)
        .unwrap_or_default();
    // Round up so a fractional second never advances the requested retry time.
    Some(delay.as_secs() + u64::from(delay.subsec_nanos() != 0))
}

fn pinned_client(
    host: &str,
    addresses: &[std::net::SocketAddr],
) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .resolve_to_addrs(host, addresses)
        .build()
        .map_err(|_| "HTTP client unavailable".to_owned())
}

#[tokio::test]
async fn pinned_client_falls_back_to_second_address() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let good = listener.local_addr().unwrap();
    let bad = std::net::SocketAddr::new("::1".parse().unwrap(), good.port());
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        assert!(socket.read(&mut [0; 1024]).await.unwrap() > 0);
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
            .await
            .unwrap();
    });
    let response = pinned_client("fixture.invalid", &[bad, good])
        .unwrap()
        .get(format!("http://fixture.invalid:{}/", good.port()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[test]
fn retry_after_accepts_seconds_and_http_dates() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_millis(500);
    assert_eq!(retry_delay(" 42 ", now), Some(42));
    assert_eq!(retry_delay("invalid", now), None);
    assert_eq!(
        retry_delay("Thu, 01 Jan 1970 00:30:00 GMT", now),
        Some(1800)
    );
    assert_eq!(retry_delay("Thu, 01 Jan 1970 00:00:00 GMT", now), Some(0));
}

/// POSTs a body to a public HTTPS URL (validated and DNS-checked like [`send_signed_json`]) and
/// returns the status, any `Retry-After` seconds and up to 4 KiB of the response body.
/// Errors never include the URL, whose path may be a credential.
pub async fn post_public_json(
    destination: &str,
    headers: &[(String, String)],
    body: Vec<u8>,
) -> Result<(u16, Option<u64>, String), String> {
    let url = validate_webhook_url(destination).map_err(str::to_owned)?;
    let host = url.host_str().expect("validated host").to_owned();
    let addresses: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host.trim_matches(['[', ']']), 443)),
    )
    .await
    .map_err(|_| "DNS lookup timed out".to_owned())?
    .map_err(|_| "DNS lookup failed".to_owned())?
    .collect();
    if addresses.is_empty() || addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err("DNS resolved to a non-public address".into());
    }
    let client = pinned_client(&host, &addresses)?;
    let mut request = client.post(url).body(body);
    for (name, value) in headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = request.send().await.map_err(|error| {
        let error = error.without_url();
        if error.is_timeout() {
            "timed out".to_owned()
        } else if error.is_connect() {
            "connection failed".to_owned()
        } else {
            "request failed".to_owned()
        }
    })?;
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| retry_delay(value, SystemTime::now()));
    let mut text = Vec::new();
    let mut response = response;
    while let Ok(Some(chunk)) = response.chunk().await {
        text.extend_from_slice(&chunk);
        if text.len() >= 4096 {
            text.truncate(4096);
            break;
        }
    }
    Ok((
        status,
        retry_after,
        String::from_utf8_lossy(&text).into_owned(),
    ))
}

pub async fn send_signed_json(
    destination: &str,
    payload: &Value,
    secret: &str,
) -> Result<StatusCode, String> {
    let url = validate_webhook_url(destination).map_err(str::to_owned)?;
    let host = url.host_str().expect("validated host").to_owned();
    let addresses: Vec<_> = tokio::net::lookup_host((host.as_str(), 443))
        .await
        .map_err(|error| format!("webhook DNS lookup failed: {error}"))?
        .collect();
    if addresses.is_empty() || addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err("webhook DNS resolved to a non-public address".into());
    }
    let body = serde_json::to_vec(payload).map_err(|error| error.to_string())?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("valid HMAC key");
    mac.update(&body);
    let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    let client = reqwest::Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .resolve(&host, addresses[0])
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .post(url)
        .header("content-type", "application/json")
        .header("x-slimlytics-signature", format!("sha256={signature}"))
        .body(body)
        .send()
        .await
        .map_err(|error| format!("webhook request failed: {error}"))?;
    if response.status().is_success() {
        Ok(response.status())
    } else {
        Err(format!("webhook returned HTTP {}", response.status()))
    }
}
