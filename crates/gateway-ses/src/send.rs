use async_trait::async_trait;
use aws_sdk_sesv2::Client;
use aws_sdk_sesv2::error::BuildError;
use aws_sdk_sesv2::primitives::Blob;
use aws_sdk_sesv2::types::{Destination, EmailContent, MessageTag, RawMessage};
use bytes::Bytes;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{MessageIdHeader, ParseError, ParsedMail, parse_mail};
use metis_gateway_stores::{Receipt, SendError, Sender};

const ACCOUNT_TAG: &str = "account";
const BLIND_COPY: &str = "bcc";
const FIRST_REGION: &str = "us-east-1";

#[derive(Debug, thiserror::Error)]
pub enum SendFailure {
    #[error("the message cannot be read")]
    Unparsed(#[source] ParseError),
    #[error("the SES request cannot be built")]
    Request(#[source] BuildError),
    #[error("SES cannot send the message")]
    Ses(#[source] BackendError),
    #[error("SES returned no message id")]
    NoMessageId,
}

fn backend(failure: SendFailure) -> SendError {
    SendError::Backend(BackendError::new(failure))
}

#[derive(Debug, Clone)]
pub struct SesSender {
    client: Client,
    region: String,
    configuration_set: Option<String>,
}

impl SesSender {
    pub const fn new(client: Client, region: String, configuration_set: Option<String>) -> Self {
        Self {
            client,
            region,
            configuration_set,
        }
    }

    fn message_id(&self, id: &str) -> Option<MessageIdHeader> {
        let host = if self.region == FIRST_REGION {
            "email.amazonses.com".to_owned()
        } else {
            format!("{}.amazonses.com", self.region)
        };
        MessageIdHeader::try_from(format!("<{id}@{host}>")).ok()
    }
}

fn index(offset: u32) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX)
}

fn without_blind_copies(raw: &[u8], mail: &ParsedMail) -> Vec<u8> {
    let mut removed: Vec<(usize, usize)> = mail
        .header_block
        .headers
        .iter()
        .filter(|header| header.name.as_str().eq_ignore_ascii_case(BLIND_COPY))
        .map(|header| (index(header.name_range.start), index(header.raw.end)))
        .collect();
    removed.sort_unstable();
    let mut kept = Vec::with_capacity(raw.len());
    let mut from = 0;
    for (start, end) in removed {
        kept.extend_from_slice(raw.get(from..start).unwrap_or_default());
        from = end.max(from);
    }
    kept.extend_from_slice(raw.get(from..).unwrap_or_default());
    kept
}

fn recipients(mail: &ParsedMail) -> Vec<String> {
    mail.head
        .to
        .iter()
        .chain(&mail.body.cc)
        .chain(&mail.body.bcc)
        .map(|mailbox| mailbox.address.as_str().to_owned())
        .collect()
}

#[async_trait]
impl Sender for SesSender {
    async fn send(&self, account: &AccountId, raw: &Bytes) -> Result<Receipt, SendError> {
        let mail = parse_mail(raw).map_err(|error| backend(SendFailure::Unparsed(error)))?;
        let message = RawMessage::builder()
            .data(Blob::new(without_blind_copies(raw, &mail)))
            .build()
            .map_err(|error| backend(SendFailure::Request(error)))?;
        let tag = MessageTag::builder()
            .name(ACCOUNT_TAG)
            .value(account.as_str())
            .build()
            .map_err(|error| backend(SendFailure::Request(error)))?;
        let sent = self
            .client
            .send_email()
            .content(EmailContent::builder().raw(message).build())
            .destination(
                Destination::builder()
                    .set_to_addresses(Some(recipients(&mail)))
                    .build(),
            )
            .from_email_address(mail.head.from.address.as_str())
            .email_tags(tag)
            .set_configuration_set_name(self.configuration_set.clone())
            .send()
            .await
            .map_err(|error| match error.as_service_error() {
                Some(refused)
                    if refused.is_message_rejected()
                        || refused.is_mail_from_domain_not_verified_exception()
                        || refused.is_bad_request_exception() =>
                {
                    SendError::Rejected(refused.to_string())
                }
                _ => backend(SendFailure::Ses(BackendError::new(error))),
            })?;
        let id = sent
            .message_id()
            .ok_or_else(|| backend(SendFailure::NoMessageId))?;
        Ok(Receipt {
            provider_id: Some(id.to_owned()),
            message_id: self.message_id(id),
        })
    }
}
