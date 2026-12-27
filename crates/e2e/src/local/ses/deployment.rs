use std::error::Error;
use std::time::Duration;

use aws_config::SdkConfig;
use aws_sdk_route53::types::{
    Change, ChangeAction, ChangeBatch, ResourceRecord, ResourceRecordSet, RrType,
};
use aws_sdk_ses::types::{IdentityVerificationAttributes, VerificationStatus};
use aws_sdk_sesv2::types::{FeatureStatus, VdmAttributes};
use metis_gateway_contract::backend::BackendError;
use serde::Deserialize;

const SIGNING_RECORD: &str = "CNAME";
const CNAME_TTL: i64 = 300;
const VERIFIED_ATTEMPTS: usize = 240;
const VERIFIED_PAUSE: Duration = Duration::from_millis(250);
const CONFIGURATION_SET: &str = "SES_CONFIGURATION_SET";

#[derive(Debug, thiserror::Error)]
pub enum DeploymentError {
    #[error("Floci refused to {step}")]
    Aws {
        step: &'static str,
        #[source]
        reason: BackendError,
    },
    #[error("the deployment lacks {0}")]
    Missing(&'static str),
    #[error("Floci did not verify {0}")]
    Unverified(String),
}

fn aws<E: Error + Send + Sync + 'static>(step: &'static str) -> impl FnOnce(E) -> DeploymentError {
    move |error| DeploymentError::Aws {
        step,
        reason: BackendError::new(error),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DnsRecord {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployment {
    pub function_arn: String,
    pub topic_arn: String,
    pub bucket: String,
    pub prefix: String,
}

impl Deployment {
    pub async fn read(config: &SdkConfig, domain: &str) -> Result<Self, DeploymentError> {
        let rules = aws_sdk_ses::Client::new(config)
            .describe_active_receipt_rule_set()
            .send()
            .await
            .map_err(aws("read the receipt rules"))?;
        let rule = rules
            .rules()
            .iter()
            .find(|rule| rule.enabled() && rule.recipients().iter().any(|name| name == domain))
            .ok_or(DeploymentError::Missing("a receipt rule for the domain"))?;
        let kept = rule
            .actions()
            .iter()
            .find_map(|action| action.s3_action())
            .ok_or(DeploymentError::Missing("a rule that keeps the mail"))?;
        let called = rule
            .actions()
            .iter()
            .find_map(|action| action.lambda_action())
            .ok_or(DeploymentError::Missing("a rule that calls the gateway"))?;
        Ok(Self {
            function_arn: called.function_arn().to_owned(),
            topic_arn: topic(config, called.function_arn()).await?,
            bucket: kept.bucket_name().to_owned(),
            prefix: kept.object_key_prefix().unwrap_or_default().to_owned(),
        })
    }
}

async fn topic(config: &SdkConfig, function: &str) -> Result<String, DeploymentError> {
    let settings = aws_sdk_lambda::Client::new(config)
        .get_function_configuration()
        .function_name(function)
        .send()
        .await
        .map_err(aws("read the function"))?;
    let set = settings
        .environment()
        .and_then(|environment| environment.variables()?.get(CONFIGURATION_SET))
        .ok_or(DeploymentError::Missing("a configuration set"))?;
    let destinations = aws_sdk_sesv2::Client::new(config)
        .get_configuration_set_event_destinations()
        .configuration_set_name(set)
        .send()
        .await
        .map_err(aws("read the configuration set"))?;
    destinations
        .event_destinations()
        .iter()
        .find_map(|destination| destination.sns_destination())
        .map(|destination| destination.topic_arn().to_owned())
        .ok_or(DeploymentError::Missing("a topic for sending events"))
}

pub async fn publish(
    config: &SdkConfig,
    domain: &str,
    records: &[DnsRecord],
) -> Result<(), DeploymentError> {
    let route53 = aws_sdk_route53::Client::new(config);
    let zone = route53
        .create_hosted_zone()
        .name(domain)
        .caller_reference(uuid::Uuid::new_v4().to_string())
        .send()
        .await
        .map_err(aws("create the hosted zone"))?;
    let zone_id = zone
        .hosted_zone()
        .map(|zone| zone.id().to_owned())
        .ok_or(DeploymentError::Missing("the hosted zone id"))?;
    let changes = records
        .iter()
        .filter(|record| record.kind == SIGNING_RECORD)
        .map(|record| {
            let value = ResourceRecord::builder()
                .value(format!("{}.", record.value))
                .build()
                .map_err(aws("describe a DKIM record"))?;
            let record = ResourceRecordSet::builder()
                .name(format!("{}.", record.name))
                .r#type(RrType::Cname)
                .ttl(CNAME_TTL)
                .resource_records(value)
                .build()
                .map_err(aws("describe a DKIM record"))?;
            Change::builder()
                .action(ChangeAction::Create)
                .resource_record_set(record)
                .build()
                .map_err(aws("describe a DKIM change"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    route53
        .change_resource_record_sets()
        .hosted_zone_id(zone_id)
        .change_batch(
            ChangeBatch::builder()
                .set_changes(Some(changes))
                .build()
                .map_err(aws("describe the DKIM changes"))?,
        )
        .send()
        .await
        .map_err(aws("publish the DKIM records"))?;
    Ok(())
}

pub async fn verified(config: &SdkConfig, domain: &str) -> Result<(), DeploymentError> {
    let ses = aws_sdk_ses::Client::new(config);
    for _ in 0..VERIFIED_ATTEMPTS {
        let identities = ses
            .get_identity_verification_attributes()
            .identities(domain)
            .send()
            .await
            .map_err(aws("read the domain's identity"))?;
        let identity = identities.verification_attributes().get(domain);
        if identity.map(IdentityVerificationAttributes::verification_status)
            == Some(&VerificationStatus::Success)
        {
            return Ok(());
        }
        tokio::time::sleep(VERIFIED_PAUSE).await;
    }
    Err(DeploymentError::Unverified(domain.to_owned()))
}

pub async fn read_tags_of_sends(config: &SdkConfig) -> Result<(), DeploymentError> {
    aws_sdk_sesv2::Client::new(config)
        .put_account_vdm_attributes()
        .vdm_attributes(
            VdmAttributes::builder()
                .vdm_enabled(FeatureStatus::Enabled)
                .build()
                .map_err(aws("describe the VDM settings"))?,
        )
        .send()
        .await
        .map_err(aws("enable message insights"))?;
    Ok(())
}
