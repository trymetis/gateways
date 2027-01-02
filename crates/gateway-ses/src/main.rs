mod blobs;
mod database;
mod events;
mod platform;
mod send;
mod settings;

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::Arc;

use aws_config::BehaviorVersion;
use lambda_runtime::service_fn;
use metis_gateway_api::{
    EmptyTrashDays, Gateway, Settings, SettingsError, SigningKeys, TokenKey, build_router,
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
use tracing::level_filters::LevelFilter;

use crate::blobs::BlobOpenError;
use crate::database::DatabaseOpenError;
use crate::events::Events;
use crate::platform::LambdaPlatform;
use crate::send::SesSender;
use crate::settings::SesSettings;
use metis_gateway_hasher_argon2::Argon2Hasher;

exactly_one!(
    ["db-sqlite", "db-libsql", "db-turso", "db-postgres"],
    "ses is built with one database feature: db-sqlite, db-libsql, db-turso or db-postgres",
    "ses is built with exactly one database feature"
);

exactly_one!(
    ["blob-local", "blob-s3"],
    "ses is built with one blob feature: blob-local or blob-s3",
    "ses is built with exactly one blob feature"
);

const LAMBDA_LOG_FORMAT: &str = "AWS_LAMBDA_LOG_FORMAT";
// NOTE: Lambda takes 6 MB a request, and a file's bytes grow by a third in the JSON it arrives in.
const LARGEST_PART: u64 = 4_500_000;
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
    Uploads(#[from] UploadsError),
    #[error("SES_INBOUND_BUCKET is required when files are not in S3")]
    NoInboundBucket,
    #[error("AWS_REGION is not set")]
    NoRegion,
    #[error("the Lambda runtime stopped: {0}")]
    Runtime(#[source] lambda_runtime::Error),
}

async fn run(vars: HashMap<String, String>) -> Result<(), StartError> {
    let shared = SharedSettings::from_vars(&vars)?;
    let own = SesSettings::from_vars(&vars)?;
    let mail = MailSettings::from_vars(&vars)?;
    let drive = DriveSettings::from_vars(&vars)?;
    let storage = StorageSettings::from_vars(&vars)?;
    let policy = shared.policy()?;
    let settings = Settings {
        empty_trash_days: EmptyTrashDays {
            mail: mail.empty_trash_days,
            drive: drive.empty_trash_days,
        },
        gateway: "ses",
        version: env!("CARGO_PKG_VERSION"),
        domain: shared.domain,
        public_url: shared.url,
        admin_key: TokenHash::new(shared.admin_key_hash.0),
        token_key: TokenKey::new(shared.token_key.0),
        signing_keys: SigningKeys::new(shared.signing_keys.0)?,
        max_body_bytes: shared.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES),
    };
    tracing::info!(domain = %settings.domain, url = %settings.public_url, "the gateway read its settings");

    let aws = aws_config::load_defaults(BehaviorVersion::latest()).await;
    let region = aws
        .region()
        .map(|region| region.as_ref().to_owned())
        .ok_or(StartError::NoRegion)?;
    let mut inbound = aws_sdk_s3::config::Builder::from(&aws).force_path_style(true);
    if let Some(inbound_region) = own.inbound_region {
        inbound = inbound.region(aws_sdk_s3::config::Region::new(inbound_region));
    }
    let platform = Arc::new(LambdaPlatform::new(reqwest::Client::new()));
    let sql = Sql::new(database::open(&vars).await?);
    let blobs::Opened { blobs, bucket } = blobs::open(&vars)?;
    let inbound_bucket = own
        .inbound_bucket
        .or(bucket)
        .ok_or(StartError::NoInboundBucket)?;
    sql.ready(&COMPONENTS, platform.now()).await?;
    tracing::info!("the database is ready");

    let uploads = Uploads::new(blobs, &storage, settings.largest_body().min(LARGEST_PART))?;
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
            Arc::new(SesSender::new(
                aws_sdk_sesv2::Client::new(&aws),
                region,
                own.configuration_set,
            )),
        ))),
        drive: Some(Arc::new(StoredDrive::new(
            sql.clone(),
            uploads,
            platform.clone(),
            drive.max_bytes,
        ))),
        calendar: Some(Arc::new(StoredCalendar::new(sql.clone(), platform.clone()))),
        contacts: Some(Arc::new(StoredContacts::new(sql.clone(), platform.clone()))),
    });

    let events = Events::new(
        gateway.clone(),
        platform,
        build_router(gateway),
        aws_sdk_s3::Client::from_conf(inbound.build()),
        inbound_bucket,
        own.inbound_prefix,
    );
    lambda_runtime::run(service_fn(move |event| events.clone().handle(event)))
        .await
        .map_err(StartError::Runtime)
}

fn logging(vars: &HashMap<String, String>, level: LevelFilter) {
    let format = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(false)
        .without_time();
    if vars
        .get(LAMBDA_LOG_FORMAT)
        .is_some_and(|format| format.eq_ignore_ascii_case("json"))
    {
        format.json().init();
    } else {
        format.init();
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let vars: HashMap<String, String> = std::env::vars().collect();
    let logs = LogSettings::from_vars(&vars);
    logging(
        &vars,
        logs.as_ref()
            .map_or(LevelFilter::INFO, |logs| logs.log_level),
    );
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
