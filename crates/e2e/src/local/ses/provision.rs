use std::collections::HashMap;

use aws_config::SdkConfig;
use aws_sdk_lambda::primitives::Blob;
use aws_sdk_lambda::types::{Environment, FunctionCode, FunctionUrlAuthType, InvokeMode, Runtime};
use aws_sdk_route53::types::{
    Change, ChangeAction, ChangeBatch, ResourceRecord, ResourceRecordSet, RrType,
};
use aws_sdk_sesv2::types::{
    EventDestinationDefinition, EventType, FeatureStatus, SnsDestination, VdmAttributes,
};

const FUNCTION: &str = "metis-gateway-ses";
const ROLE: &str = "arn:aws:iam::000000000000:role/metis-gateway-ses";
const HANDLER: &str = "bootstrap";
const TIMEOUT_SECONDS: i32 = 60;
const MEMORY_MB: i32 = 1024;
const TOPIC: &str = "metis-gateway-ses-events";
const DESTINATION: &str = "metis-gateway-ses-sns";
const DKIM_HOST: &str = "dkim.amazonses.com";
const CNAME_TTL: i64 = 300;
const URL_PATH: &str = "/lambda-url/";
const LAMBDA_URL_LABEL: &str = ".lambda-url.";

#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    #[error("Floci refused to {step}: {reason}")]
    Aws { step: &'static str, reason: String },
    #[error("Floci answered {0} without the value it should carry")]
    Missing(&'static str),
    #[error("the function URL {0} names no URL id")]
    Url(String),
}

fn aws(step: &'static str) -> impl FnOnce(String) -> ProvisionError {
    move |reason| ProvisionError::Aws { step, reason }
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub floci_url: String,
    pub domain: String,
    pub bucket: String,
    pub configuration_set: String,
    pub zip: Vec<u8>,
    pub environment: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provisioned {
    pub function_arn: String,
    pub topic_arn: String,
    pub gateway_url: String,
}

async fn verify_domain(config: &SdkConfig, domain: &str) -> Result<(), ProvisionError> {
    let ses = aws_sdk_sesv2::Client::new(config);
    let created = ses
        .create_email_identity()
        .email_identity(domain)
        .send()
        .await
        .map_err(|error| aws("create the domain identity")(error.to_string()))?;
    let tokens = created
        .dkim_attributes()
        .map(|attributes| attributes.tokens().to_vec())
        .ok_or(ProvisionError::Missing("the domain identity's DKIM tokens"))?;
    let route53 = aws_sdk_route53::Client::new(config);
    let zone = route53
        .create_hosted_zone()
        .name(domain)
        .caller_reference(uuid::Uuid::new_v4().to_string())
        .send()
        .await
        .map_err(|error| aws("create the hosted zone")(error.to_string()))?;
    let zone_id = zone
        .hosted_zone()
        .map(|zone| zone.id().to_owned())
        .ok_or(ProvisionError::Missing("the hosted zone id"))?;
    let changes = tokens
        .iter()
        .map(|token| {
            let record = ResourceRecordSet::builder()
                .name(format!("{token}._domainkey.{domain}."))
                .r#type(RrType::Cname)
                .ttl(CNAME_TTL)
                .resource_records(
                    ResourceRecord::builder()
                        .value(format!("{token}.{DKIM_HOST}."))
                        .build()
                        .map_err(|error| aws("describe a DKIM record")(error.to_string()))?,
                )
                .build()
                .map_err(|error| aws("describe a DKIM record")(error.to_string()))?;
            Change::builder()
                .action(ChangeAction::Create)
                .resource_record_set(record)
                .build()
                .map_err(|error| aws("describe a DKIM change")(error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    route53
        .change_resource_record_sets()
        .hosted_zone_id(zone_id)
        .change_batch(
            ChangeBatch::builder()
                .set_changes(Some(changes))
                .build()
                .map_err(|error| aws("describe the DKIM changes")(error.to_string()))?,
        )
        .send()
        .await
        .map_err(|error| aws("publish the DKIM records")(error.to_string()))?;
    ses.get_email_identity()
        .email_identity(domain)
        .send()
        .await
        .map_err(|error| aws("refresh the domain identity")(error.to_string()))?;
    ses.put_account_vdm_attributes()
        .vdm_attributes(
            VdmAttributes::builder()
                .vdm_enabled(FeatureStatus::Enabled)
                .build()
                .map_err(|error| aws("describe the VDM settings")(error.to_string()))?,
        )
        .send()
        .await
        .map_err(|error| aws("enable message insights")(error.to_string()))?;
    Ok(())
}

async fn events(config: &SdkConfig, configuration_set: &str) -> Result<String, ProvisionError> {
    let sns = aws_sdk_sns::Client::new(config);
    let topic_arn = sns
        .create_topic()
        .name(TOPIC)
        .send()
        .await
        .map_err(|error| aws("create the event topic")(error.to_string()))?
        .topic_arn()
        .map(str::to_owned)
        .ok_or(ProvisionError::Missing("the topic ARN"))?;
    let ses = aws_sdk_sesv2::Client::new(config);
    ses.create_configuration_set()
        .configuration_set_name(configuration_set)
        .send()
        .await
        .map_err(|error| aws("create the configuration set")(error.to_string()))?;
    ses.create_configuration_set_event_destination()
        .configuration_set_name(configuration_set)
        .event_destination_name(DESTINATION)
        .event_destination(
            EventDestinationDefinition::builder()
                .enabled(true)
                .set_matching_event_types(Some(vec![
                    EventType::Send,
                    EventType::Delivery,
                    EventType::Bounce,
                    EventType::Reject,
                    EventType::RenderingFailure,
                ]))
                .sns_destination(
                    SnsDestination::builder()
                        .topic_arn(&topic_arn)
                        .build()
                        .map_err(|error| aws("describe the SNS destination")(error.to_string()))?,
                )
                .build(),
        )
        .send()
        .await
        .map_err(|error| aws("add the event destination")(error.to_string()))?;
    Ok(topic_arn)
}

fn url_id(function_url: &str) -> Result<String, ProvisionError> {
    let host = function_url
        .split_once("://")
        .map_or(function_url, |(_, rest)| rest);
    host.split_once(LAMBDA_URL_LABEL)
        .map(|(id, _)| id.to_owned())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| ProvisionError::Url(function_url.to_owned()))
}

async fn function(
    config: &SdkConfig,
    plan: &Plan,
    topic_arn: &str,
) -> Result<(String, String), ProvisionError> {
    let lambda = aws_sdk_lambda::Client::new(config);
    let environment = |extra: Option<(&str, &str)>| {
        let mut variables = plan.environment.clone();
        if let Some((name, value)) = extra {
            variables.insert(name.to_owned(), value.to_owned());
        }
        Environment::builder()
            .set_variables(Some(variables))
            .build()
    };
    let created = lambda
        .create_function()
        .function_name(FUNCTION)
        .runtime(Runtime::Providedal2023)
        .role(ROLE)
        .handler(HANDLER)
        .timeout(TIMEOUT_SECONDS)
        .memory_size(MEMORY_MB)
        .code(
            FunctionCode::builder()
                .zip_file(Blob::new(plan.zip.clone()))
                .build(),
        )
        .environment(environment(None))
        .send()
        .await
        .map_err(|error| aws("create the function")(error.to_string()))?;
    let function_arn = created
        .function_arn()
        .map(str::to_owned)
        .ok_or(ProvisionError::Missing("the function ARN"))?;
    let url = lambda
        .create_function_url_config()
        .function_name(FUNCTION)
        .auth_type(FunctionUrlAuthType::None)
        .invoke_mode(InvokeMode::ResponseStream)
        .send()
        .await
        .map_err(|error| aws("create the function URL")(error.to_string()))?;
    for (statement, action, via_url) in [
        ("url-invoke", "lambda:InvokeFunctionUrl", false),
        ("url-function", "lambda:InvokeFunction", true),
    ] {
        let mut permission = lambda
            .add_permission()
            .function_name(FUNCTION)
            .statement_id(statement)
            .action(action)
            .principal("*");
        if via_url {
            permission = permission.invoked_via_function_url(true);
        } else {
            permission = permission.function_url_auth_type(FunctionUrlAuthType::None);
        }
        permission
            .send()
            .await
            .map_err(|error| aws("open the function URL")(error.to_string()))?;
    }
    lambda
        .add_permission()
        .function_name(FUNCTION)
        .statement_id("sns-invoke")
        .action("lambda:InvokeFunction")
        .principal("sns.amazonaws.com")
        .source_arn(topic_arn)
        .send()
        .await
        .map_err(|error| aws("let SNS invoke the function")(error.to_string()))?;
    let gateway_url = format!(
        "{}{URL_PATH}{}",
        plan.floci_url.trim_end_matches('/'),
        url_id(url.function_url())?
    );
    lambda
        .update_function_configuration()
        .function_name(FUNCTION)
        .environment(environment(Some(("GATEWAY_URL", &gateway_url))))
        .send()
        .await
        .map_err(|error| aws("give the function its URL")(error.to_string()))?;
    Ok((function_arn, gateway_url))
}

pub async fn provision(config: &SdkConfig, plan: &Plan) -> Result<Provisioned, ProvisionError> {
    aws_sdk_s3::Client::from_conf(
        aws_sdk_s3::config::Builder::from(config)
            .force_path_style(true)
            .build(),
    )
    .create_bucket()
    .bucket(&plan.bucket)
    .send()
    .await
    .map_err(|error| aws("create the bucket")(error.to_string()))?;
    verify_domain(config, &plan.domain).await?;
    let topic_arn = events(config, &plan.configuration_set).await?;
    let (function_arn, gateway_url) = function(config, plan, &topic_arn).await?;
    aws_sdk_sns::Client::new(config)
        .subscribe()
        .topic_arn(&topic_arn)
        .protocol("lambda")
        .endpoint(&function_arn)
        .send()
        .await
        .map_err(|error| aws("subscribe the function to the event topic")(error.to_string()))?;
    Ok(Provisioned {
        function_arn,
        topic_arn,
        gateway_url,
    })
}

#[cfg(test)]
mod tests;
