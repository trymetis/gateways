mod control;
mod platform;
mod post;
mod settings;
mod storage;
#[cfg(test)]
mod test_gateway;

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use metis_gateway_api::{
    EmptyTrashDays, Gateway, SPEC_VERSION, Settings, SettingsError, SigningKeys, TokenKey,
    build_router, sweep,
};
use metis_gateway_blob_local::LocalBlobs;
use metis_gateway_config::SettingError;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::drive::Transfer;
use metis_gateway_contract::oauth::TokenHash;
use metis_gateway_contract::platform::Platform;
use metis_gateway_db::{Component, MigrateError, Sql};
use metis_gateway_db_sqlite::{SqliteDatabase, SqliteError};
use metis_gateway_hasher_argon2::Argon2Hasher;
use metis_gateway_stores::{
    AsciiSlugger, DriveSettings, LocalAccounts, LogSettings, MailSettings, SharedSettings,
    SharedSettingsError, StorageSettings, StoredCalendar, StoredChanges, StoredContacts,
    StoredDrive, StoredMail, StoredOAuth, StoredSubscriptions, Uploads, UploadsError,
};
use tokio::net::TcpListener;
use tracing::level_filters::LevelFilter;

use crate::platform::TokioPlatform;
use crate::post::Post;
use crate::settings::{TestSettings, with_defaults};
use crate::storage::LinkedBlobs;

const DEFAULT_MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const DAY: Duration = Duration::from_hours(24);
const READERS: NonZeroUsize = NonZeroUsize::new(4).unwrap();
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
    #[error("no key can be made")]
    Random(#[source] BackendError),
    #[error("the folder {} cannot be made", .0.display())]
    Folder(PathBuf, #[source] std::io::Error),
    #[error(transparent)]
    Database(#[from] SqliteError),
    #[error(transparent)]
    Migrate(#[from] MigrateError),
    #[error(transparent)]
    Uploads(#[from] UploadsError),
    #[error("the gateway cannot listen")]
    Listen(#[source] std::io::Error),
    #[error("the gateway stopped serving")]
    Serve(#[source] std::io::Error),
}

struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    fn new() -> Result<Self, StartError> {
        let path =
            std::env::temp_dir().join(format!("metis-gateway-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).map_err(|error| StartError::Folder(path.clone(), error))?;
        Ok(Self(path))
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!(folder = %self.0.display(), error = %Chain(&error), "the folder was not removed");
        }
    }
}

async fn assemble(
    vars: &HashMap<String, String>,
    folder: &Path,
    post: Post,
) -> Result<(Arc<Gateway>, LinkedBlobs), StartError> {
    let shared = SharedSettings::from_vars(vars)?;
    let mail = MailSettings::from_vars(vars)?;
    let drive = DriveSettings::from_vars(vars)?;
    let storage = StorageSettings::from_vars(vars)?;
    let storage = StorageSettings {
        transfer: storage.transfer.or(Some(Transfer::Relay)),
        ..storage
    };
    let policy = shared.policy()?;
    let settings = Settings {
        empty_trash_days: EmptyTrashDays {
            mail: mail.empty_trash_days,
            drive: drive.empty_trash_days,
        },
        gateway: "test",
        version: SPEC_VERSION,
        domain: shared.domain,
        public_url: shared.url,
        admin_key: TokenHash::new(shared.admin_key_hash.0),
        token_key: TokenKey::new(shared.token_key.0),
        signing_keys: SigningKeys::new(shared.signing_keys.0)?,
        max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
    };
    let platform = Arc::new(TokioPlatform::default());
    let sql = Sql::new(Arc::new(SqliteDatabase::open(
        folder.join("gateway.db"),
        READERS,
    )?));
    let linked = LinkedBlobs::new(
        LocalBlobs::new(folder.join("blobs")),
        settings.public_url.as_str(),
    );
    let blobs = Arc::new(linked.clone());
    sql.migrate(&COMPONENTS, platform.now()).await?;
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
            Arc::new(post),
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
    Ok((gateway, linked))
}

async fn tidy(gateway: Arc<Gateway>) {
    loop {
        if let Err(error) = sweep(&gateway).await {
            tracing::error!(error = %Chain(&error), "old trash and uploads were not all deleted");
        }
        tokio::time::sleep(DAY).await;
    }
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

async fn run(vars: HashMap<String, String>) -> Result<(), StartError> {
    let own = TestSettings::from_vars(&vars)?;
    let vars = with_defaults(vars, own.listen).map_err(StartError::Random)?;
    let folder = TemporaryFolder::new()?;
    let (post, parcels) = Post::new();
    let (gateway, blobs) = assemble(&vars, &folder.0, post.clone()).await?;
    tokio::spawn(post.clone().run(Arc::clone(&gateway), parcels));
    tokio::spawn(tidy(Arc::clone(&gateway)));
    let listener = TcpListener::bind(own.listen)
        .await
        .map_err(StartError::Listen)?;
    tracing::info!(address = %own.listen, url = %gateway.settings.public_url, domain = %gateway.settings.domain, "the test gateway is listening");
    let router = build_router(Arc::clone(&gateway))
        .merge(storage::router(blobs))
        .merge(control::router(gateway, post));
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
            tracing::error!(error = %Chain(&error), "the test gateway stopped");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
