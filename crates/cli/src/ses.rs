mod aws;
mod mail;
mod policy;
mod storage;

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use aws_config::SdkConfig;
use aws_sdk_eventbridge::types::Target;
use aws_sdk_iam::error::ProvideErrorMetadata;
use aws_sdk_lambda::client::Waiters as _;
use aws_sdk_lambda::primitives::Blob;
use aws_sdk_lambda::types::{
    Architecture, Environment, FunctionCode, FunctionUrlAuthType, InvokeMode, Runtime,
};
use metis_gateway_contract::address::Domain;

pub use self::aws::AwsError;
use self::aws::refused;
use self::policy::Place;
use crate::answer::DnsRecord;
use crate::database;
use crate::env;
use crate::error::CliError;
use crate::keys::NewKeys;
use crate::output::print_progress;
use crate::setting::{self, Change};

pub const PROVIDER: &str = "ses";
const INBOUND_PREFIX: &str = "inbound/";
const POLICY_NAME: &str = "gateway";
const HANDLER: &str = "bootstrap";
const MEMORY_MB: i32 = 1024;
const TIMEOUT_SECONDS: i32 = 300;
const DAILY: &str = "cron(0 3 * * ? *)";
const READY_WITHIN: Duration = Duration::from_mins(2);
const ROLE_ATTEMPTS: usize = 18;
const ROLE_PAUSE: Duration = Duration::from_secs(5);

type Settings = HashMap<String, String>;

#[derive(Debug, thiserror::Error)]
pub enum SesError {
    #[error("the function {function} belongs to another domain, {domain}")]
    Taken { function: String, domain: String },
    #[error("DATABASE_URL is not set; the gateway keeps its data in that database")]
    NoDatabase,
    #[error("AWS has no region; give it with --region or AWS_REGION")]
    NoRegion,
    #[error(
        "STORAGE_TRANSFER cannot be relay on AWS, because Lambda receives no part as large as S3 needs"
    )]
    NoRelay,
}

impl SesError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Taken { .. } => "taken",
            Self::NoDatabase | Self::NoRegion | Self::NoRelay => "setting",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Searched {
    NoKeys,
    NoRegion,
    Region(String),
}

impl fmt::Display for Searched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoKeys => Ok(()),
            Self::NoRegion => f.write_str(
                "; AWS was not searched, because no region is set or given with --region",
            ),
            Self::Region(region) => write!(
                f,
                "; on AWS only the region {region} was searched, and --region names another"
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Function {
    arn: String,
    settings: Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployed {
    pub url: String,
    pub function: String,
}

impl Function {
    pub fn url(&self) -> Option<String> {
        self.settings.get(setting::URL).cloned()
    }
}

#[derive(Debug)]
pub struct Site {
    config: SdkConfig,
    region: String,
    account: String,
    domain: Domain,
    name: String,
    bucket: String,
}

pub fn release_file(database_url: &str) -> Result<String, CliError> {
    let database = database::driver(database_url)?;
    Ok(format!("metis-gateway-ses-arm64-{database}-s3.zip"))
}

pub fn settings(current: Option<&Function>) -> Result<Settings, CliError> {
    let mut settings = current.map_or_else(Settings::new, |function| function.settings.clone());
    settings.extend(database::given(&env::variables())?);
    Ok(settings)
}

pub fn database_url(settings: &Settings) -> Result<&str, SesError> {
    let url = settings.get(database::URL);
    Ok(url.ok_or(SesError::NoDatabase)?)
}

impl Site {
    pub async fn open(domain: &Domain, region: Option<String>) -> Result<Self, CliError> {
        Self::of(aws::load(region).await, domain).await
    }

    pub async fn find(domain: &Domain) -> Result<Result<Self, Searched>, CliError> {
        let config = aws::load(None).await;
        if config.region().is_none() {
            return Ok(Err(Searched::NoRegion));
        }
        if !aws::has_credentials(&config).await {
            return Ok(Err(Searched::NoKeys));
        }
        Self::of(config, domain).await.map(Ok)
    }

    pub fn searched(&self) -> Searched {
        Searched::Region(self.region.clone())
    }

    async fn of(config: SdkConfig, domain: &Domain) -> Result<Self, CliError> {
        let region = config.region().ok_or(SesError::NoRegion)?.to_string();
        let identity = aws_sdk_sts::Client::new(&config)
            .get_caller_identity()
            .send()
            .await
            .map_err(refused("accept the credentials"))?;
        let account = identity.account.ok_or(AwsError::Missing("the account"))?;
        let name = format!("metis-gateway-{}", domain.as_str().replace('.', "-"));
        Ok(Self {
            config,
            region,
            bucket: format!("{name}-{account}"),
            account,
            domain: domain.clone(),
            name,
        })
    }

    fn place(&self) -> Place<'_> {
        Place {
            region: &self.region,
            account: &self.account,
            domain: self.domain.as_str(),
            name: &self.name,
            bucket: &self.bucket,
        }
    }

    fn lambda(&self) -> aws_sdk_lambda::Client {
        aws_sdk_lambda::Client::new(&self.config)
    }

    pub async fn function(&self) -> Result<Option<Function>, CliError> {
        let found = self
            .lambda()
            .get_function_configuration()
            .function_name(&self.name)
            .send()
            .await;
        let found = match found {
            Ok(found) => found,
            Err(error) if error.code() == Some("ResourceNotFoundException") => {
                return Ok(None);
            }
            Err(error) => return Err(refused("read the function")(error).into()),
        };
        let settings = found
            .environment
            .and_then(|environment| environment.variables)
            .unwrap_or_default();
        let arn = found
            .function_arn
            .ok_or(AwsError::Missing("the function's name"))?;
        match settings.get(setting::DOMAIN) {
            Some(domain) if domain != self.domain.as_str() => Err(SesError::Taken {
                function: self.name.clone(),
                domain: domain.clone(),
            }
            .into()),
            _ => Ok(Some(Function { arn, settings })),
        }
    }

    pub async fn deploy(
        &self,
        zip: Vec<u8>,
        mut settings: Settings,
        current: Option<&Function>,
        keys: Option<&NewKeys>,
    ) -> Result<Deployed, CliError> {
        self.make_bucket().await?;
        print_progress("The file storage is ready");
        let topic = self.make_events().await?;
        let role = self.make_role().await?;
        for (name, value) in [
            (setting::DOMAIN, self.domain.as_str()),
            ("S3_BUCKET", &self.bucket),
            ("SES_CONFIGURATION_SET", &self.name),
            ("SES_INBOUND_PREFIX", INBOUND_PREFIX),
        ] {
            settings.insert(name.to_owned(), value.to_owned());
        }
        if let Some(endpoint) = self.config.endpoint_url() {
            settings.insert("S3_ENDPOINT".to_owned(), endpoint.to_owned());
            settings.insert("S3_PATH_STYLE".to_owned(), true.to_string());
        }
        if let Some(keys) = keys {
            for (name, value) in [
                (setting::ADMIN_KEY, &keys.admin_key_hash),
                (setting::TOKEN_KEY, &keys.token_key),
                (setting::SIGNING_KEYS, &keys.signing_key),
            ] {
                settings.insert(name.to_owned(), value.clone());
            }
        }
        let function = match current {
            Some(current) => {
                self.replace_code(zip).await?;
                current.arn.clone()
            }
            None => self.create_function(&role, zip, &settings).await?,
        };
        let url = self.make_url().await?;
        settings.insert(setting::URL.to_owned(), url.clone());
        self.configure(settings).await?;
        self.subscribe(&topic, &function).await?;
        self.schedule(&function).await?;
        print_progress(&format!("The gateway is deployed at {url}"));
        Ok(Deployed { url, function })
    }

    async fn make_role(&self) -> Result<String, CliError> {
        let iam = aws_sdk_iam::Client::new(&self.config);
        let created = iam
            .create_role()
            .role_name(&self.name)
            .assume_role_policy_document(policy::assumed_by_lambda())
            .send()
            .await;
        let role = match created {
            Ok(created) => created.role,
            Err(error) if error.code() == Some("EntityAlreadyExists") => {
                iam.get_role()
                    .role_name(&self.name)
                    .send()
                    .await
                    .map_err(refused("read the role"))?
                    .role
            }
            Err(error) => return Err(refused("create the role")(error).into()),
        };
        iam.put_role_policy()
            .role_name(&self.name)
            .policy_name(POLICY_NAME)
            .policy_document(self.place().of_gateway())
            .send()
            .await
            .map_err(refused("set what the role may do"))?;
        Ok(role.ok_or(AwsError::Missing("the role"))?.arn)
    }

    async fn create_function(
        &self,
        role: &str,
        zip: Vec<u8>,
        settings: &Settings,
    ) -> Result<String, CliError> {
        let lambda = self.lambda();
        let code = FunctionCode::builder().zip_file(Blob::new(zip)).build();
        let mut attempt = 0;
        let created = loop {
            let created = lambda
                .create_function()
                .function_name(&self.name)
                .runtime(Runtime::Providedal2023)
                .architectures(Architecture::Arm64)
                .role(role)
                .handler(HANDLER)
                .timeout(TIMEOUT_SECONDS)
                .memory_size(MEMORY_MB)
                .code(code.clone())
                .environment(environment(settings.clone()))
                .send()
                .await;
            attempt += 1;
            match created {
                Err(error)
                    if attempt < ROLE_ATTEMPTS
                        && error.code() == Some("InvalidParameterValueException") =>
                {
                    tokio::time::sleep(ROLE_PAUSE).await;
                }
                created => break created.map_err(refused("create the function"))?,
            }
        };
        lambda
            .wait_until_function_active_v2()
            .function_name(&self.name)
            .wait(READY_WITHIN)
            .await
            .map_err(refused("start the function"))?;
        Ok(created
            .function_arn
            .ok_or(AwsError::Missing("the function's name"))?)
    }

    async fn replace_code(&self, zip: Vec<u8>) -> Result<(), CliError> {
        self.lambda()
            .update_function_code()
            .function_name(&self.name)
            .architectures(Architecture::Arm64)
            .zip_file(Blob::new(zip))
            .send()
            .await
            .map_err(refused("update the function"))?;
        self.updated().await
    }

    async fn updated(&self) -> Result<(), CliError> {
        self.lambda()
            .wait_until_function_updated_v2()
            .function_name(&self.name)
            .wait(READY_WITHIN)
            .await
            .map_err(refused("finish updating the function"))?;
        Ok(())
    }

    async fn configure(&self, settings: Settings) -> Result<(), CliError> {
        self.lambda()
            .update_function_configuration()
            .function_name(&self.name)
            .timeout(TIMEOUT_SECONDS)
            .memory_size(MEMORY_MB)
            .environment(environment(settings))
            .send()
            .await
            .map_err(refused("change the function's settings"))?;
        self.updated().await
    }

    async fn make_url(&self) -> Result<String, CliError> {
        let lambda = self.lambda();
        let found = lambda
            .get_function_url_config()
            .function_name(&self.name)
            .send()
            .await;
        let url = match found {
            Ok(found) => found.function_url,
            Err(error) if error.code() == Some("ResourceNotFoundException") => {
                lambda
                    .create_function_url_config()
                    .function_name(&self.name)
                    .auth_type(FunctionUrlAuthType::None)
                    .invoke_mode(InvokeMode::ResponseStream)
                    .send()
                    .await
                    .map_err(refused("give the function its address"))?
                    .function_url
            }
            Err(error) => return Err(refused("read the function's address")(error).into()),
        };
        self.allow("url", |permission| {
            permission
                .action("lambda:InvokeFunctionUrl")
                .principal("*")
                .function_url_auth_type(FunctionUrlAuthType::None)
        })
        .await?;
        self.allow("url-function", |permission| {
            permission
                .action("lambda:InvokeFunction")
                .principal("*")
                .invoked_via_function_url(true)
        })
        .await?;
        Ok(url.trim_end_matches('/').to_owned())
    }

    async fn allow(
        &self,
        statement: &str,
        what: impl FnOnce(Permission) -> Permission + Send,
    ) -> Result<(), CliError> {
        let permission = self
            .lambda()
            .add_permission()
            .function_name(&self.name)
            .statement_id(statement);
        match what(permission).send().await {
            Ok(_) => Ok(()),
            Err(error) if error.code() == Some("ResourceConflictException") => Ok(()),
            Err(error) => Err(refused("let the function be called")(error).into()),
        }
    }

    async fn schedule(&self, function: &str) -> Result<(), CliError> {
        let events = aws_sdk_eventbridge::Client::new(&self.config);
        let rule = events
            .put_rule()
            .name(&self.name)
            .schedule_expression(DAILY)
            .send()
            .await
            .map_err(refused("schedule the daily job"))?
            .rule_arn
            .ok_or(AwsError::Missing("the daily job"))?;
        self.allow("daily", |permission| {
            permission
                .action("lambda:InvokeFunction")
                .principal("events.amazonaws.com")
                .source_arn(rule)
        })
        .await?;
        let target = Target::builder()
            .id(&self.name)
            .arn(function)
            .build()
            .map_err(refused("describe the daily job"))?;
        events
            .put_targets()
            .rule(&self.name)
            .targets(target)
            .send()
            .await
            .map_err(refused("schedule the daily job"))?;
        Ok(())
    }

    pub async fn set(&self, function: &Function, change: &Change) -> Result<(), CliError> {
        change.check(function.settings.clone())?;
        if change.asks_for_relay() {
            return Err(SesError::NoRelay.into());
        }
        let mut settings = function.settings.clone();
        match &change.value {
            Some(value) => settings.insert(change.name.clone(), value.clone()),
            None => settings.remove(&change.name),
        };
        self.configure(settings).await
    }

    pub async fn replace_admin_key(
        &self,
        function: &Function,
        hash: String,
    ) -> Result<(), CliError> {
        let mut settings = function.settings.clone();
        settings.insert(setting::ADMIN_KEY.to_owned(), hash);
        self.configure(settings).await
    }

    pub async fn add_signing_key(&self, function: &Function, key: &str) -> Result<(), CliError> {
        let mut settings = function.settings.clone();
        let keys = settings.get(setting::SIGNING_KEYS);
        let keys = setting::signing_keys(key, keys.map(String::as_str));
        settings.insert(setting::SIGNING_KEYS.to_owned(), keys);
        self.configure(settings).await
    }

    pub async fn receive(&self, function: &str) -> Result<Vec<DnsRecord>, CliError> {
        self.route_mail(function).await?;
        print_progress("Received mail goes to the gateway");
        self.identity().await
    }

    pub async fn remove(&self) -> Result<(), CliError> {
        self.function().await?;
        self.stop_mail().await?;
        print_progress("No more mail goes to the gateway");
        let events = aws_sdk_eventbridge::Client::new(&self.config);
        let stopped = events
            .remove_targets()
            .rule(&self.name)
            .ids(&self.name)
            .send()
            .await;
        tolerating(stopped, "ResourceNotFoundException", "stop the daily job")?;
        let unscheduled = events.delete_rule().name(&self.name).send().await;
        tolerating(
            unscheduled,
            "ResourceNotFoundException",
            "stop the daily job",
        )?;
        let deleted = self
            .lambda()
            .delete_function()
            .function_name(&self.name)
            .send()
            .await;
        tolerating(deleted, "ResourceNotFoundException", "delete the function")?;
        self.delete_events().await?;
        let iam = aws_sdk_iam::Client::new(&self.config);
        let policy = iam
            .delete_role_policy()
            .role_name(&self.name)
            .policy_name(POLICY_NAME)
            .send()
            .await;
        tolerating(policy, "NoSuchEntity", "delete the role")?;
        let role = iam.delete_role().role_name(&self.name).send().await;
        tolerating(role, "NoSuchEntity", "delete the role")?;
        print_progress("The gateway is deleted");
        Ok(())
    }
}

type Permission = aws_sdk_lambda::operation::add_permission::builders::AddPermissionFluentBuilder;

fn environment(settings: Settings) -> Environment {
    Environment::builder().set_variables(Some(settings)).build()
}

fn tolerating<T, E>(result: Result<T, E>, missing: &str, step: &'static str) -> Result<(), AwsError>
where
    E: std::error::Error + Send + Sync + 'static + ProvideErrorMetadata,
{
    match result {
        Ok(_) => Ok(()),
        Err(error) if error.code() == Some(missing) => Ok(()),
        Err(error) => Err(refused(step)(error)),
    }
}
