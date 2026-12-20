mod blobs;
mod database;
mod hasher;
mod inbound;
mod platform;
mod send;
mod settings;

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use metis_gateway_api::{Gateway, Settings, SettingsError, SigningKeys, TokenKey, build_router};
use metis_gateway_config::SettingError;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::Platform;
use metis_gateway_db::{Component, MigrateError, Sql};
use metis_gateway_stores::{
    DriveSettings, DriveStoreError, LocalAccounts, SharedSettings, SharedSettingsError,
    StoredCalendar, StoredChanges, StoredContacts, StoredDrive, StoredMail, StoredOAuth,
    StoredSubscriptions,
};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use crate::blobs::BlobOpenError;
use crate::database::DatabaseOpenError;
use crate::hasher::Argon2Hasher;
use crate::inbound::Inbound;
use crate::platform::TokioPlatform;
use resend_rs::{ConfigBuilder, Resend};

use crate::send::ResendSender;
use crate::settings::ResendSettings;

#[cfg(not(any(
    feature = "db-sqlite",
    feature = "db-libsql",
    feature = "db-turso",
    feature = "db-postgres"
)))]
compile_error!(
    "resend is built with one database feature: db-sqlite, db-libsql, db-turso or db-postgres"
);

#[cfg(any(
    all(feature = "db-sqlite", feature = "db-libsql"),
    all(feature = "db-sqlite", feature = "db-turso"),
    all(feature = "db-sqlite", feature = "db-postgres"),
    all(feature = "db-libsql", feature = "db-turso"),
    all(feature = "db-libsql", feature = "db-postgres"),
    all(feature = "db-turso", feature = "db-postgres")
))]
compile_error!("resend is built with exactly one database feature");

#[cfg(not(any(feature = "blob-local", feature = "blob-s3")))]
compile_error!("resend is built with one blob feature: blob-local or blob-s3");

#[cfg(all(feature = "blob-local", feature = "blob-s3"))]
compile_error!("resend is built with exactly one blob feature");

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

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error(transparent)]
    Shared(#[from] SharedSettingsError),
    #[error(transparent)]
    Keys(#[from] SettingsError),
    #[error(transparent)]
    Database(#[from] DatabaseOpenError),
    #[error(transparent)]
    Blobs(#[from] BlobOpenError),
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error(transparent)]
    Drive(#[from] DriveStoreError),
    #[error("the gateway cannot listen: {0}")]
    Listen(#[source] std::io::Error),
    #[error("the gateway stopped serving: {0}")]
    Serve(#[source] std::io::Error),
}

async fn shutdown() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut terminate =
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(terminate) => terminate,
                Err(error) => {
                    tracing::warn!(%error, "SIGTERM cannot be watched");
                    let _ = interrupt.await;
                    return;
                }
            };
        tokio::select! {
            _ = interrupt => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = interrupt.await;
    }
}

async fn run() -> Result<(), StartError> {
    let vars: HashMap<String, String> = std::env::vars().collect();
    let shared = SharedSettings::from_vars(&vars)?;
    let own = ResendSettings::from_vars(&vars)?;
    let drive = DriveSettings::from_vars(&vars)?;
    let policy = shared.policy()?;
    let settings = Settings {
        domain: shared.domain,
        public_url: shared.url,
        admin_key: TokenHash::new(shared.admin_key_sha256.0),
        token_key: TokenKey::new(shared.token_key.0),
        signing_keys: SigningKeys::new(shared.signing_keys.0)?,
        max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
    };

    let http = reqwest::Client::new();
    let platform = Arc::new(TokioPlatform::new(http.clone()));
    let resend = Arc::new(Resend::with_config(
        ConfigBuilder::new(own.api_key.expose())
            .client(http.clone())
            .build(),
    ));
    let sql = Sql::new(database::open(&vars).await?);
    let blobs = blobs::open(&vars)?;
    sql.migrate(&COMPONENTS, platform.now()).await?;

    let gateway = Arc::new(Gateway {
        settings,
        platform: platform.clone(),
        accounts: Arc::new(LocalAccounts::new(
            sql.clone(),
            Arc::new(Argon2Hasher),
            platform.clone(),
            policy,
        )),
        oauth: Arc::new(StoredOAuth::new(sql.clone())),
        subscriptions: Arc::new(StoredSubscriptions::new(sql.clone())),
        changes: Arc::new(StoredChanges::new(sql.clone())),
        mail: Some(Arc::new(StoredMail::new(
            sql.clone(),
            blobs.clone(),
            platform.clone(),
            Arc::new(ResendSender::new(resend.clone())),
        ))),
        drive: Some(Arc::new(StoredDrive::new(
            sql.clone(),
            blobs,
            platform.clone(),
            drive,
        )?)),
        calendar: Some(Arc::new(StoredCalendar::new(sql.clone(), platform.clone()))),
        contacts: Some(Arc::new(StoredContacts::new(sql.clone(), platform))),
    });

    let inbound = Inbound::new(gateway.clone(), sql, resend, http, own.webhook_secret);
    let every = Duration::try_from(own.poll_seconds.0).unwrap_or(Duration::from_secs(300));
    tokio::spawn(inbound.clone().poll(every));
    let router = build_router(gateway).merge(inbound.router());
    let listener = TcpListener::bind(own.listen)
        .await
        .map_err(StartError::Listen)?;
    tracing::info!(address = %own.listen, "the gateway is listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await
        .map_err(StartError::Serve)
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the gateway stopped");
            ExitCode::FAILURE
        }
    }
}
