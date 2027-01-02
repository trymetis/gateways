mod console;
mod platform;
mod send;
mod settings;

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use axum::body::Body;
use axum::http::header::CONTENT_LENGTH;
use bytes::Bytes;
use futures_channel::oneshot;
use metis_gateway_api::{
    EmptyTrashDays, Gateway, Incoming, Settings, SettingsError, SigningKeys, TokenKey, Verdict,
    build_router, ingest, sweep,
};
use metis_gateway_blob::BlobStore;
use metis_gateway_blob_r2::{Chunks, R2Blobs, R2Error, R2Signer};
use metis_gateway_config::SettingError;
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::mail::parse_mail;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::Platform;
use metis_gateway_db::{Component, MigrateError, Sql};
use metis_gateway_db_d1::D1;
use metis_gateway_stores::{
    AsciiSlugger, DriveSettings, LocalAccounts, LogSettings, MailSettings, Policy, SharedSettings,
    SharedSettingsError, StorageSettings, StoredCalendar, StoredChanges, StoredContacts,
    StoredDrive, StoredMail, StoredOAuth, StoredSubscriptions, Uploads, UploadsError,
};
use tower_service::Service as _;
use tracing::level_filters::LevelFilter;
use worker::send::{SendFuture, SendWrapper};
use worker::{
    Context, Env, ForwardableEmailMessage, Request, ScheduleContext, ScheduledEvent, event,
};

use crate::console::Console;
use crate::platform::{Lifetime, WorkerPlatform};
use crate::send::WorkerSender;
use crate::settings::{R2Settings, SignerError};
use metis_gateway_hasher_webcrypto::Pbkdf2Hasher;

const DATABASE: &str = "DB";
const BLOBS: &str = "BLOBS";
const EMAIL: &str = "EMAIL";
const DMARC_FAILED: &str = "dmarc=fail";
const AUTHENTICATION_RESULTS: &str = "authentication-results";
const ROUTING_VERIFIER: &str = "mx.cloudflare.net";
const HEADERS_END: &[u8] = b"\r\n\r\n";
const DEFAULT_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const COMPONENTS: [Component; 8] = [
    Component::Accounts,
    Component::OAuth,
    Component::Subscriptions,
    Component::Changes,
    Component::Mail,
    Component::Drive,
    Component::Calendar,
    Component::Contacts,
];

static CONFIG: OnceLock<Config> = OnceLock::new();
static MIGRATED: OnceLock<()> = OnceLock::new();

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error(transparent)]
    Shared(#[from] SharedSettingsError),
    #[error(transparent)]
    Keys(#[from] SettingsError),
    #[error(transparent)]
    Signer(#[from] SignerError),
    #[error("the {0} binding is missing: {1}")]
    Binding(&'static str, String),
    #[error(transparent)]
    Blobs(#[from] R2Error),
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error(transparent)]
    Uploads(#[from] UploadsError),
}

#[derive(Debug)]
struct Config {
    settings: Settings,
    policy: Policy,
    drive: DriveSettings,
    storage: StorageSettings,
    signer: Option<R2Signer>,
}

fn vars(env: &Env) -> HashMap<String, String> {
    SharedSettings::names()
        .into_iter()
        .chain(LogSettings::names())
        .chain(MailSettings::names())
        .chain(DriveSettings::names())
        .chain(StorageSettings::names())
        .chain(R2Settings::names())
        .filter_map(|name| {
            env.var(name)
                .ok()
                .map(|value| (name.to_owned(), value.to_string()))
        })
        .collect()
}

fn read(vars: &HashMap<String, String>) -> Result<Config, StartError> {
    let shared = SharedSettings::from_vars(vars)?;
    let mail = MailSettings::from_vars(vars)?;
    let drive = DriveSettings::from_vars(vars)?;
    let storage = StorageSettings::from_vars(vars)?;
    let policy = shared.policy()?;
    Ok(Config {
        settings: Settings {
            empty_trash_days: EmptyTrashDays {
                mail: mail.empty_trash_days,
                drive: drive.empty_trash_days,
            },
            gateway: "cloudflare",
            version: env!("CARGO_PKG_VERSION"),
            domain: shared.domain,
            public_url: shared.url,
            admin_key: TokenHash::new(shared.admin_key_hash.0),
            token_key: TokenKey::new(shared.token_key.0),
            signing_keys: SigningKeys::new(shared.signing_keys.0)?,
            max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
        },
        policy,
        drive,
        storage,
        signer: R2Settings::from_vars(vars)?.signer()?,
    })
}

fn config(env: &Env) -> Result<&'static Config, StartError> {
    if let Some(config) = CONFIG.get() {
        return Ok(config);
    }
    let vars = vars(env);
    let logs = LogSettings::from_vars(&vars);
    let _ = tracing_subscriber::fmt()
        .with_max_level(
            logs.as_ref()
                .map_or(LevelFilter::INFO, |logs| logs.log_level),
        )
        .with_ansi(false)
        .without_time()
        .with_writer(Console)
        .try_init();
    logs?;
    let config = read(&vars)?;
    tracing::info!(domain = %config.settings.domain, url = %config.settings.public_url, "the gateway read its settings");
    Ok(CONFIG.get_or_init(|| config))
}

fn binding(name: &'static str) -> impl FnOnce(worker::Error) -> StartError {
    move |error| StartError::Binding(name, error.to_string())
}

async fn assemble(env: &Env, context: Lifetime) -> Result<Arc<Gateway>, StartError> {
    let config = config(env)?;
    let platform = Arc::new(WorkerPlatform::new(context));
    let sql = Sql::new(Arc::new(D1::new(
        env.d1(DATABASE).map_err(binding(DATABASE))?,
    )));
    let blobs: Arc<dyn BlobStore> = Arc::new(R2Blobs::new(
        env.bucket(BLOBS).map_err(binding(BLOBS))?,
        config.signer.clone(),
    )?);
    let sender = WorkerSender::new(env.send_email(EMAIL).map_err(binding(EMAIL))?);
    if MIGRATED.get().is_none() {
        sql.migrate(&COMPONENTS, platform.now()).await?;
        let _ = MIGRATED.set(());
    }
    let uploads = Uploads::new(blobs, &config.storage, config.settings.largest_body())?;
    Ok(Arc::new(Gateway {
        settings: config.settings.clone(),
        platform: platform.clone(),
        slugger: Arc::new(AsciiSlugger),
        accounts: Arc::new(LocalAccounts::new(
            sql.clone(),
            Arc::new(Pbkdf2Hasher),
            platform.clone(),
            config.policy,
        )),
        oauth: Arc::new(StoredOAuth::new(sql.clone())),
        subscriptions: Arc::new(StoredSubscriptions::new(sql.clone())),
        changes: Arc::new(StoredChanges::new(sql.clone())),
        mail: Some(Arc::new(StoredMail::new(
            sql.clone(),
            uploads.clone(),
            platform.clone(),
            Arc::new(sender),
        ))),
        drive: Some(Arc::new(StoredDrive::new(
            sql.clone(),
            uploads,
            platform.clone(),
            config.drive.max_bytes,
        ))),
        calendar: Some(Arc::new(StoredCalendar::new(sql.clone(), platform.clone()))),
        contacts: Some(Arc::new(StoredContacts::new(sql, platform))),
    }))
}

fn headers(raw: &[u8]) -> &[u8] {
    raw.windows(HEADERS_END.len())
        .position(|window| window == HEADERS_END)
        .and_then(|end| raw.get(..end + HEADERS_END.len()))
        .unwrap_or(raw)
}

fn spam(raw: &[u8]) -> bool {
    parse_mail(headers(raw))
        .ok()
        .and_then(|mail| {
            mail.header_block.headers.into_iter().find(|header| {
                header
                    .name
                    .as_str()
                    .eq_ignore_ascii_case(AUTHENTICATION_RESULTS)
            })
        })
        .is_some_and(|header| {
            let results = header.value.trim_start().to_ascii_lowercase();
            results.starts_with(ROUTING_VERIFIER) && results.contains(DMARC_FAILED)
        })
}

fn failure(error: &(dyn std::error::Error + 'static)) -> worker::Error {
    worker::Error::RustError(Chain(error).to_string())
}

fn unstarted(error: &StartError) -> worker::Error {
    tracing::error!(error = %Chain(error), "the gateway cannot start");
    failure(error)
}

fn carried(request: &Request) -> worker::Result<axum::http::Request<Body>> {
    let size = request
        .headers()
        .get(CONTENT_LENGTH.as_str())?
        .and_then(|length| length.parse().ok());
    let body = match request.inner().body() {
        Some(stream) => Body::from_stream(Chunks::of(&stream, size)?),
        None => Body::empty(),
    };
    let mut carried = axum::http::Request::builder()
        .method(request.method().as_ref())
        .uri(request.inner().url());
    for (name, value) in request.headers() {
        carried = carried.header(name, value);
    }
    Ok(carried.body(body)?)
}

#[event(fetch)]
async fn fetch(
    request: Request,
    env: Env,
    context: Context,
) -> worker::Result<axum::http::Response<Body>> {
    let gateway = assemble(&env, Lifetime::Event(context))
        .await
        .map_err(|error| unstarted(&error))?;
    let request = carried(&request)?;
    let platform = gateway.platform.clone();
    let (answer, answered) = oneshot::channel();
    platform.defer(Box::pin(SendFuture::new(async move {
        let Ok(response) = build_router(gateway).call(request).await;
        let _ = answer.send(response);
    })));
    answered
        .await
        .map_err(|error| worker::Error::RustError(error.to_string()))
}

fn receive(
    message: ForwardableEmailMessage,
    env: Env,
    context: Context,
) -> SendFuture<impl Future<Output = worker::Result<()>>> {
    SendFuture::new(async move {
        let gateway = assemble(&env, Lifetime::Event(context))
            .await
            .map_err(|error| unstarted(&error))?;
        let raw = Bytes::from(message.raw_bytes().await?);
        let recipients = EmailAddress::from_str(&message.to()).into_iter().collect();
        let verdict = if spam(&raw) {
            Verdict::Spam
        } else {
            Verdict::Clean
        };
        tracing::debug!(bytes = raw.len(), ?verdict, "an email arrived");
        ingest(
            &gateway,
            Incoming {
                raw,
                recipients,
                verdict,
                provider_id: None,
            },
        )
        .await
        .map_err(|error| {
            tracing::error!(error = %Chain(&error), "a received email could not be stored");
            failure(&error)
        })?;
        Ok(())
    })
}

#[event(email)]
async fn email(message: ForwardableEmailMessage, env: Env, context: Context) -> worker::Result<()> {
    receive(message, env, context).await
}

fn tidy(env: Env, context: ScheduleContext) -> SendFuture<impl Future<Output = ()>> {
    SendFuture::new(async move {
        let gateway = match assemble(&env, Lifetime::Schedule(SendWrapper(context))).await {
            Ok(gateway) => gateway,
            Err(error) => {
                tracing::error!(error = %Chain(&error), "the gateway cannot start");
                return;
            }
        };
        if let Err(error) = sweep(&gateway).await {
            tracing::error!(error = %Chain(&error), "old trash and uploads were not all deleted");
        }
    })
}

#[event(scheduled)]
async fn scheduled(_: ScheduledEvent, env: Env, context: ScheduleContext) {
    tidy(env, context).await;
}

#[cfg(test)]
mod tests;
