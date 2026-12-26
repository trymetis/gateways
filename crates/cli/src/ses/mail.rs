use aws_sdk_ses::error::ProvideErrorMetadata as _;
use aws_sdk_ses::types::{
    InvocationType, LambdaAction, ReceiptAction, ReceiptRule, S3Action, TlsPolicy,
};
use aws_sdk_sesv2::types::{EventDestinationDefinition, EventType, SnsDestination};

use super::aws::{AwsError, refused};
use super::{INBOUND_PREFIX, Site, tolerating};
use crate::answer::DnsRecord;
use crate::error::CliError;
use crate::output::print_progress;

const RULE_SET: &str = "metis-gateway";
const DESTINATION: &str = "gateway";
const MAIL_PRIORITY: u16 = 10;

fn destination(topic: &str) -> Result<EventDestinationDefinition, AwsError> {
    let topic = SnsDestination::builder()
        .topic_arn(topic)
        .build()
        .map_err(refused("describe the delivery events"))?;
    Ok(EventDestinationDefinition::builder()
        .enabled(true)
        .set_matching_event_types(Some(vec![
            EventType::Send,
            EventType::Delivery,
            EventType::DeliveryDelay,
            EventType::Bounce,
            EventType::Reject,
            EventType::RenderingFailure,
        ]))
        .sns_destination(topic)
        .build())
}

impl Site {
    fn sesv2(&self) -> aws_sdk_sesv2::Client {
        aws_sdk_sesv2::Client::new(&self.config)
    }

    fn receipts(&self) -> aws_sdk_ses::Client {
        aws_sdk_ses::Client::new(&self.config)
    }

    pub(super) async fn make_events(&self) -> Result<String, CliError> {
        let sns = aws_sdk_sns::Client::new(&self.config);
        let topic = sns
            .create_topic()
            .name(&self.name)
            .send()
            .await
            .map_err(refused("create the topic for delivery events"))?
            .topic_arn
            .ok_or(AwsError::Missing("the topic for delivery events"))?;
        sns.set_topic_attributes()
            .topic_arn(&topic)
            .attribute_name("Policy")
            .attribute_value(self.place().of_topic(&topic))
            .send()
            .await
            .map_err(refused("let SES publish delivery events"))?;
        let ses = self.sesv2();
        let created = ses
            .create_configuration_set()
            .configuration_set_name(&self.name)
            .send()
            .await;
        tolerating(
            created,
            "AlreadyExistsException",
            "create the configuration set",
        )?;
        let step = "send delivery events to the topic";
        let added = ses
            .create_configuration_set_event_destination()
            .configuration_set_name(&self.name)
            .event_destination_name(DESTINATION)
            .event_destination(destination(&topic)?)
            .send()
            .await;
        match added {
            Ok(_) => {}
            Err(error) if error.code() == Some("AlreadyExistsException") => {
                ses.update_configuration_set_event_destination()
                    .configuration_set_name(&self.name)
                    .event_destination_name(DESTINATION)
                    .event_destination(destination(&topic)?)
                    .send()
                    .await
                    .map_err(refused(step))?;
            }
            Err(error) => return Err(refused(step)(error).into()),
        }
        Ok(topic)
    }

    pub(super) async fn subscribe(&self, topic: &str, function: &str) -> Result<(), CliError> {
        self.allow("events", |permission| {
            permission
                .action("lambda:InvokeFunction")
                .principal("sns.amazonaws.com")
                .source_arn(topic)
        })
        .await?;
        aws_sdk_sns::Client::new(&self.config)
            .subscribe()
            .topic_arn(topic)
            .protocol("lambda")
            .endpoint(function)
            .send()
            .await
            .map_err(refused("bring delivery events to the function"))?;
        Ok(())
    }

    pub(super) async fn delete_events(&self) -> Result<(), CliError> {
        let set = self
            .sesv2()
            .delete_configuration_set()
            .configuration_set_name(&self.name)
            .send()
            .await;
        tolerating(set, "NotFoundException", "delete the configuration set")?;
        let topic = format!("arn:aws:sns:{}:{}:{}", self.region, self.account, self.name);
        let topic = aws_sdk_sns::Client::new(&self.config)
            .delete_topic()
            .topic_arn(topic)
            .send()
            .await;
        tolerating(topic, "NotFound", "delete the topic for delivery events")?;
        Ok(())
    }

    async fn active_rules(&self) -> Result<Option<(String, bool)>, CliError> {
        let active = self
            .receipts()
            .describe_active_receipt_rule_set()
            .send()
            .await
            .map_err(refused("read the rules for received mail"))?;
        let ours = active.rules().iter().any(|rule| rule.name() == self.name);
        Ok(active
            .metadata
            .and_then(|set| set.name)
            .map(|set| (set, ours)))
    }

    async fn make_rule_set(&self) -> Result<String, CliError> {
        let step = "create the rules for received mail";
        let ses = self.receipts();
        let created = ses
            .create_receipt_rule_set()
            .rule_set_name(RULE_SET)
            .send()
            .await;
        tolerating(created, "AlreadyExists", step)?;
        ses.set_active_receipt_rule_set()
            .rule_set_name(RULE_SET)
            .send()
            .await
            .map_err(refused(step))?;
        Ok(RULE_SET.to_owned())
    }

    pub(super) async fn route_mail(&self, function: &str) -> Result<(), CliError> {
        let ses = self.receipts();
        let (set, ours) = match self.active_rules().await? {
            Some(active) => active,
            None => (self.make_rule_set().await?, false),
        };
        self.allow("receipts", |permission| {
            permission
                .action("lambda:InvokeFunction")
                .principal("ses.amazonaws.com")
                .source_account(&self.account)
                .source_arn(self.place().rule(&set))
        })
        .await?;
        let step = "bring received mail to the function";
        let keep = S3Action::builder()
            .bucket_name(&self.bucket)
            .object_key_prefix(INBOUND_PREFIX)
            .build()
            .map_err(refused(step))?;
        let call = LambdaAction::builder()
            .function_arn(function)
            .invocation_type(InvocationType::Event)
            .build()
            .map_err(refused(step))?;
        let rule = ReceiptRule::builder()
            .name(&self.name)
            .enabled(true)
            .scan_enabled(true)
            .tls_policy(TlsPolicy::Optional)
            .recipients(self.domain.as_str())
            .actions(ReceiptAction::builder().s3_action(keep).build())
            .actions(ReceiptAction::builder().lambda_action(call).build())
            .build()
            .map_err(refused(step))?;
        if ours {
            ses.update_receipt_rule()
                .rule_set_name(set)
                .rule(rule)
                .send()
                .await
                .map_err(refused(step))?;
        } else {
            ses.create_receipt_rule()
                .rule_set_name(set)
                .rule(rule)
                .send()
                .await
                .map_err(refused(step))?;
        }
        Ok(())
    }

    pub(super) async fn stop_mail(&self) -> Result<(), CliError> {
        if let Some((set, true)) = self.active_rules().await? {
            self.receipts()
                .delete_receipt_rule()
                .rule_set_name(set)
                .rule_name(&self.name)
                .send()
                .await
                .map_err(refused("stop the mail"))?;
        }
        Ok(())
    }

    pub async fn identity(&self) -> Result<Vec<DnsRecord>, CliError> {
        let domain = self.domain.as_str();
        let created = self
            .sesv2()
            .create_email_identity()
            .email_identity(domain)
            .send()
            .await;
        tolerating(created, "AlreadyExistsException", "add the domain")?;
        let step = "read the domain's DNS records";
        let mut found = self
            .receipts()
            .get_identity_dkim_attributes()
            .identities(domain)
            .send()
            .await
            .map_err(refused(step))?
            .dkim_attributes;
        let signing = found
            .remove(domain)
            .ok_or(AwsError::Missing("the domain's DNS records"))?;
        let mail = DnsRecord::new(
            "MX".to_owned(),
            domain.to_owned(),
            format!("inbound-smtp.{}.amazonaws.com", self.region),
            Some(MAIL_PRIORITY),
        );
        let keys = signing.dkim_tokens().iter().map(|token| {
            DnsRecord::new(
                "CNAME".to_owned(),
                format!("{token}._domainkey.{domain}"),
                format!("{token}.dkim.amazonses.com"),
                None,
            )
        });
        Ok(std::iter::once(mail).chain(keys).collect())
    }

    pub async fn warn_of_sandbox(&self) -> Result<(), CliError> {
        let account = self
            .sesv2()
            .get_account()
            .send()
            .await
            .map_err(refused("read the SES account"))?;
        if !account.production_access_enabled {
            print_progress(
                "SES still has this account in its sandbox, so only verified addresses receive mail from it. Ask AWS for production access.",
            );
        }
        Ok(())
    }
}
