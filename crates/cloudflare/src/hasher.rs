use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use metis_gateway_contract::account::Password;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_stores::{PasswordHash, PasswordHasher};
use web_sys::{Crypto, CryptoKey, Pbkdf2Params, SubtleCrypto};
use worker::js_sys::{Array, Reflect, Uint8Array, global};
use worker::send::SendFuture;
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::wasm_bindgen_futures::JsFuture;

const ALGORITHM: &str = "pbkdf2-sha256";
const ITERATIONS: u32 = 100_000;
const SALT_BYTES: usize = 16;
const HASH_BYTES: usize = 32;
const HASH_BITS: u32 = 256;

#[derive(Debug, thiserror::Error)]
pub enum HashError {
    #[error("Web Crypto cannot derive the hash: {0}")]
    Crypto(String),
    #[error("no random salt is available: {0}")]
    Salt(String),
    #[error("the stored hash is not a pbkdf2-sha256 string")]
    Format,
}

fn crypto(error: &JsValue) -> BackendError {
    BackendError::new(HashError::Crypto(format!("{error:?}")))
}

fn subtle() -> Result<SubtleCrypto, BackendError> {
    let crypto: Crypto = Reflect::get(&global(), &JsValue::from_str("crypto"))
        .map_err(|error| crypto(&error))?
        .unchecked_into();
    Ok(crypto.subtle())
}

fn derive(
    password: Vec<u8>,
    salt: Vec<u8>,
    iterations: u32,
) -> SendFuture<impl Future<Output = Result<Vec<u8>, BackendError>>> {
    SendFuture::new(async move {
        let subtle = subtle()?;
        let usages = Array::of1(&JsValue::from_str("deriveBits"));
        let imported = subtle
            .import_key_with_str(
                "raw",
                &Uint8Array::from(password.as_slice()),
                "PBKDF2",
                false,
                &usages,
            )
            .map_err(|error| crypto(&error))?;
        let key: CryptoKey = JsFuture::from(imported)
            .await
            .map_err(|error| crypto(&error))?
            .unchecked_into();
        let params = Pbkdf2Params::new(
            "PBKDF2",
            &JsValue::from_str("SHA-256"),
            iterations,
            &Uint8Array::from(salt.as_slice()),
        );
        let derived = subtle
            .derive_bits_with_object(&params, &key, HASH_BITS)
            .map_err(|error| crypto(&error))?;
        let bits = JsFuture::from(derived)
            .await
            .map_err(|error| crypto(&error))?;
        Ok(Uint8Array::new(&bits).to_vec())
    })
}

fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}

struct Stored {
    iterations: u32,
    salt: Vec<u8>,
    hash: Vec<u8>,
}

fn parse(stored: &str) -> Option<Stored> {
    let mut parts = stored.strip_prefix('$')?.split('$');
    if parts.next()? != ALGORITHM {
        return None;
    }
    let iterations = parts
        .next()?
        .split(',')
        .find_map(|param| param.strip_prefix("i="))?
        .parse()
        .ok()?;
    let salt = STANDARD_NO_PAD.decode(parts.next()?).ok()?;
    let hash = STANDARD_NO_PAD.decode(parts.next()?).ok()?;
    parts.next().is_none().then_some(Stored {
        iterations,
        salt,
        hash,
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Pbkdf2Hasher;

#[async_trait]
impl PasswordHasher for Pbkdf2Hasher {
    async fn hash(&self, password: &Password) -> Result<PasswordHash, BackendError> {
        let mut salt = vec![0_u8; SALT_BYTES];
        getrandom::fill(&mut salt)
            .map_err(|error| BackendError::new(HashError::Salt(error.to_string())))?;
        let password = password.expose().as_bytes().to_vec();
        let hash = derive(password, salt.clone(), ITERATIONS).await?;
        Ok(PasswordHash::new(format!(
            "${ALGORITHM}$i={ITERATIONS},l={HASH_BYTES}${}${}",
            STANDARD_NO_PAD.encode(salt),
            STANDARD_NO_PAD.encode(hash)
        )))
    }

    async fn verify(
        &self,
        password: &Password,
        stored: &PasswordHash,
    ) -> Result<bool, BackendError> {
        let stored = parse(stored.as_str()).ok_or_else(|| BackendError::new(HashError::Format))?;
        let password = password.expose().as_bytes().to_vec();
        let hash = derive(password, stored.salt, stored.iterations).await?;
        Ok(same(&hash, &stored.hash))
    }
}
