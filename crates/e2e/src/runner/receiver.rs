use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum_server::tls_rustls::RustlsConfig;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use jiff::Timestamp;
use metis_gateway_contract::backend::Chain;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;

use super::check::Failure;
use super::http::Api;

pub const PATH: &str = "/notify";
const WINDOW_SECONDS: i64 = 300;
const SIGNATURE_PREFIX: &str = "ed25519=";

#[derive(Debug, Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Debug, Deserialize)]
struct Jwk {
    kid: String,
    x: String,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub body: Value,
    pub verified: Result<(), String>,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub listen: SocketAddr,
    pub host: String,
    pub port: u16,
    pub cert: PathBuf,
    pub key: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Receiver {
    pub url: String,
    pub received: Arc<Mutex<Vec<Notification>>>,
}

#[derive(Debug, Clone)]
struct Shared {
    keys: Arc<HashMap<String, VerifyingKey>>,
    received: Arc<Mutex<Vec<Notification>>>,
}

fn verify(
    keys: &HashMap<String, VerifyingKey>,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(), String> {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| format!("the notification has no {name} header"))
    };
    let key = keys
        .get(header("metis-push-key")?)
        .ok_or("the notification names a key the gateway does not publish")?;
    let timestamp = header("metis-push-timestamp")?;
    let seconds: i64 = timestamp
        .parse()
        .map_err(|_| "the push timestamp is not a number".to_owned())?;
    if (Timestamp::now().as_second() - seconds).abs() > WINDOW_SECONDS {
        return Err("the push timestamp is outside the window".to_owned());
    }
    let encoded = header("metis-push-signature")?
        .strip_prefix(SIGNATURE_PREFIX)
        .ok_or("the signature does not start with ed25519=")?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| "the signature is not base64".to_owned())?;
    let signature = Signature::from_slice(&bytes)
        .map_err(|_| "the signature has the wrong length".to_owned())?;
    let mut signed = format!("{timestamp}.").into_bytes();
    signed.extend_from_slice(body);
    key.verify_strict(&signed, &signature)
        .map_err(|_| "the signature does not verify".to_owned())
}

async fn notify(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let verified = verify(&shared.keys, &headers, &body);
    let parsed = serde_json::from_slice(&body).unwrap_or(Value::Null);
    shared.received.lock().await.push(Notification {
        body: parsed,
        verified,
    });
    StatusCode::NO_CONTENT
}

async fn keys(api: &Api) -> Result<HashMap<String, VerifyingKey>, Failure> {
    let jwks: Jwks = api.get("/.well-known/jwks.json").await?.json()?;
    jwks.keys
        .into_iter()
        .map(|jwk| {
            let bytes = URL_SAFE_NO_PAD
                .decode(&jwk.x)
                .map_err(|_| Failure::new(format!("key {} is not base64url", jwk.kid)))?;
            let array: [u8; 32] = bytes
                .try_into()
                .map_err(|_| Failure::new(format!("key {} is not 32 bytes", jwk.kid)))?;
            let key = VerifyingKey::from_bytes(&array)
                .map_err(|_| Failure::new(format!("key {} is not an Ed25519 key", jwk.kid)))?;
            Ok((jwk.kid, key))
        })
        .collect()
}

pub async fn start(api: &Api, settings: &Settings) -> Result<Receiver, Failure> {
    let config = RustlsConfig::from_pem_file(&settings.cert, &settings.key)
        .await
        .map_err(|error| {
            Failure::new(format!("the receiver certificate cannot be read: {error}"))
        })?;
    let received = Arc::new(Mutex::new(Vec::new()));
    let shared = Shared {
        keys: Arc::new(keys(api).await?),
        received: received.clone(),
    };
    let router = Router::new().route(PATH, post(notify)).with_state(shared);
    let listen = settings.listen;
    tokio::spawn(async move {
        if let Err(error) = axum_server::bind_rustls(listen, config)
            .serve(router.into_make_service())
            .await
        {
            tracing::error!(error = %Chain(&error), "the notification receiver stopped");
        }
    });
    Ok(Receiver {
        url: format!("https://{}:{}{PATH}", settings.host, settings.port),
        received,
    })
}

#[cfg(test)]
mod tests;
