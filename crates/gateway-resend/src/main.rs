mod blobs;
mod database;
mod finish;
mod inbound;
mod platform;
mod send;
mod settings;

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::middleware::from_fn;
use metis_gateway_api::{
    EmptyTrashDays, Gateway, Settings, SettingsError, SigningKeys, TokenKey, build_router, sweep,
};
use metis_gateway_config::{SettingError, exactly_one};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::Platform;
use metis_gateway_db::{Component, MigrateError, Sql};
use metis_gateway_stores::{
    AsciiSlugger, DriveSettings, LocalAccounts, LogSettings, MailSettings, SharedSettings,
    SharedSettingsError, StorageSettings, StoredCalendar, StoredChanges, StoredContacts,
    StoredDrive, StoredMail, StoredOAuth, StoredSubscriptions, Uploads, UploadsError,
};
use tokio::net::TcpListener;
use tracing::level_filters::LevelFilter;

use crate::blobs::BlobOpenError;
use crate::database::DatabaseOpenError;
use crate::inbound::Inbound;
use crate::platform::TokioPlatform;
use metis_gateway_hasher_argon2::Argon2Hasher;
use resend_rs::{ConfigBuilder, Resend};

use crate::send::ResendSender;
use crate::settings::ResendSettings;

exactly_one!(
    ["db-sqlite", "db-libsql", "db-turso", "db-postgres"],
    "resend is built with one database feature: db-sqlite, db-libsql, db-turso or db-postgres",
    "resend is built with exactly one database feature"
);

exactly_one!(
    ["blob-local", "blob-s3"],
    "resend is built with one blob feature: blob-local or blob-s3",
    "resend is built with exactly one blob feature"
);

const DEFAULT_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;

const DAY: Duration = Duration::from_hours(24);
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
    Uploads(#[from] UploadsError),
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
                    tracing::warn!(error = %Chain(&error), "SIGTERM cannot be watched");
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

async fn tidy(gateway: Arc<Gateway>) {
    loop {
        if let Err(error) = sweep(&gateway).await {
            tracing::error!(error = %Chain(&error), "old trash and uploads were not all deleted");
        }
        tokio::time::sleep(DAY).await;
    }
}

async fn run(vars: HashMap<String, String>) -> Result<(), StartError> {
    let shared = SharedSettings::from_vars(&vars)?;
    let own = ResendSettings::from_vars(&vars)?;
    let mail = MailSettings::from_vars(&vars)?;
    let drive = DriveSettings::from_vars(&vars)?;
    let storage = StorageSettings::from_vars(&vars)?;
    let policy = shared.policy()?;
    let settings = Settings {
        empty_trash_days: EmptyTrashDays {
            mail: mail.empty_trash_days,
            drive: drive.empty_trash_days,
        },
        gateway: "resend",
        version: env!("CARGO_PKG_VERSION"),
        domain: shared.domain,
        public_url: shared.url,
        admin_key: TokenHash::new(shared.admin_key_hash.0),
        token_key: TokenKey::new(shared.token_key.0),
        signing_keys: SigningKeys::new(shared.signing_keys.0)?,
        max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
    };
    tracing::info!(domain = %settings.domain, url = %settings.public_url, "the gateway read its settings");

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
    tracing::info!("the database is ready");

    let uploads = Uploads::new(blobs, &storage, settings.largest_body())?;
    let gateway = Arc::new(Gateway {
        settings,
        platform: platform.clone(),
        slugger: Arc::new(AsciiSlugger),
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
            uploads.clone(),
            platform.clone(),
            Arc::new(ResendSender::new(resend.clone())),
        ))),
        drive: Some(Arc::new(StoredDrive::new(
            sql.clone(),
            uploads,
            platform.clone(),
            drive.max_bytes,
        ))),
        calendar: Some(Arc::new(StoredCalendar::new(sql.clone(), platform.clone()))),
        contacts: Some(Arc::new(StoredContacts::new(sql, platform))),
    });

    let inbound = Inbound::new(gateway.clone(), resend, http);
    let every = Duration::try_from(own.poll_every.0).unwrap_or(Duration::from_secs(300));
    tracing::info!(seconds = every.as_secs(), "the catch-up poll is running");
    tokio::spawn(inbound.clone().poll(every));
    tokio::spawn(tidy(gateway.clone()));
    let router = build_router(gateway);
    let router = if let Some(secret) = own.webhook_secret {
        router.merge(inbound.router(secret))
    } else {
        tracing::info!("no webhook secret is set, so mail arrives by the poll alone");
        router
    };
    let router = router.layer(from_fn(finish::finish));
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
    let vars: HashMap<String, String> = std::env::vars().collect();
    let logs = LogSettings::from_vars(&vars);
    tracing_subscriber::fmt()
        .with_max_level(
            logs.as_ref()
                .map_or(LevelFilter::INFO, |logs| logs.log_level),
        )
        .init();
    let outcome = match logs {
        Ok(_) => run(vars).await,
        Err(error) => Err(error.into()),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "the gateway stopped");
            ExitCode::FAILURE
        }
    }
}
