use metis_gateway_macros::DebugCustom;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use metis_gateway_contract::address::Mailbox;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{MessageIdHeader, ParseError, ParsedMail, parse_mail};
use metis_gateway_stores::{Receipt, SendError, Sender};
use resend_rs::Resend;
use resend_rs::types::{CreateAttachment, CreateEmailBaseOptions, EmailEvent, Tag};

const PASSED_HEADERS: [&str; 5] = [
    "message-id",
    "in-reply-to",
    "references",
    "list-unsubscribe",
    "list-unsubscribe-post",
];
const LARGEST_MESSAGE: u64 = 40_000_000;
const ACCOUNT_TAG: &str = "account";
const REFUSING_STATUSES: [u16; 3] = [400, 403, 422];
const ID_LIMIT: Duration = Duration::from_secs(10);
const ID_PAUSE: Duration = Duration::from_millis(500);

#[derive(Debug, thiserror::Error)]
pub enum SendFailure {
    #[error("the message cannot be read")]
    Unparsed(#[source] ParseError),
    #[error("the message carries no Message-ID")]
    NoMessageId,
    #[error("Resend cannot send the message")]
    Resend(#[source] resend_rs::Error),
}

#[derive(Clone, DebugCustom)]
#[debug(name_only)]
pub struct ResendSender {
    resend: Arc<Resend>,
}

impl ResendSender {
    pub const fn new(resend: Arc<Resend>) -> Self {
        Self { resend }
    }

    async fn assigned(&self, id: &str) -> Option<MessageIdHeader> {
        loop {
            match self.resend.emails.get(id).await {
                Ok(email) => {
                    if let Some(header) = email.message_id {
                        return message_id_header(&header);
                    }
                    if matches!(
                        email.last_event,
                        EmailEvent::Failed | EmailEvent::Suppressed
                    ) {
                        tracing::debug!(
                            email = id,
                            "Resend did not send the email, so it has no Message-ID"
                        );
                        return None;
                    }
                    tracing::debug!(email = id, "the sent email has no Message-ID yet");
                }
                Err(error) if passing(&error) => {
                    tracing::debug!(email = id, error = %Chain(&error), "the sent email cannot be read back yet");
                }
                Err(error) => {
                    tracing::warn!(email = id, error = %Chain(&error), "the sent email's Message-ID cannot be read back");
                    return None;
                }
            }
            tokio::time::sleep(ID_PAUSE).await;
        }
    }
}

fn passing(error: &resend_rs::Error) -> bool {
    match error {
        resend_rs::Error::Http(error) => !error.is_decode(),
        resend_rs::Error::RateLimit { .. } => true,
        resend_rs::Error::Resend { status, .. } => *status == 404 || *status >= 500,
        _ => false,
    }
}

pub fn message_id_header(text: &str) -> Option<MessageIdHeader> {
    let bracketed = if text.starts_with('<') {
        text.to_owned()
    } else {
        format!("<{text}>")
    };
    MessageIdHeader::try_from(bracketed).ok()
}

fn mailbox(mailbox: &Mailbox) -> String {
    mailbox.name.as_ref().map_or_else(
        || mailbox.address.as_str().to_owned(),
        |name| {
            format!(
                "\"{}\" <{}>",
                name.as_str().replace('\\', "\\\\").replace('"', "\\\""),
                mailbox.address.as_str()
            )
        },
    )
}

fn email(mail: &ParsedMail, account: &AccountId) -> CreateEmailBaseOptions {
    let mut email = CreateEmailBaseOptions::new(
        mailbox(&mail.head.from),
        mail.head.to.iter().map(mailbox),
        mail.head.subject.as_str(),
    )
    .with_tag(Tag::new(ACCOUNT_TAG, account.as_str()));
    if let Some(html) = &mail.body.html {
        email = email.with_html(html);
    }
    if let Some(text) = &mail.body.text {
        email = email.with_text(text);
    }
    for copied in &mail.body.cc {
        email = email.with_cc(&mailbox(copied));
    }
    for blind in &mail.body.bcc {
        email = email.with_bcc(&mailbox(blind));
    }
    if !mail.body.reply_to.is_empty() {
        let replies: Vec<String> = mail.body.reply_to.iter().map(mailbox).collect();
        email = email.with_reply_multiple(&replies);
    }
    for header in &mail.header_block.headers {
        let name = header.name.as_str();
        if PASSED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            email = email.with_header(name, &header.value);
        }
    }
    for attachment in &mail.attachments {
        let mut file = CreateAttachment::from_content(attachment.bytes.to_vec())
            .with_filename(
                attachment
                    .filename
                    .as_ref()
                    .map_or("attachment", |name| name.as_str()),
            )
            .with_content_type(&attachment.sent_type());
        if attachment.inline
            && let Some(content_id) = &attachment.content_id
        {
            file = file.with_content_id(content_id.as_str().trim_matches(['<', '>']));
        }
        email = email.with_attachment(file);
    }
    email
}

#[async_trait]
impl Sender for ResendSender {
    fn largest_message(&self) -> u64 {
        LARGEST_MESSAGE
    }

    async fn send(&self, account: &AccountId, raw: &Bytes) -> Result<Receipt, SendError> {
        let mail =
            parse_mail(raw).map_err(|error| BackendError::new(SendFailure::Unparsed(error)))?;
        let message_id = mail
            .message_id_header
            .as_ref()
            .ok_or_else(|| BackendError::new(SendFailure::NoMessageId))?;
        let sent = self
            .resend
            .emails
            .send(email(&mail, account).with_idempotency_key(message_id.as_str()))
            .await
            .map_err(|error| match error {
                resend_rs::Error::Resend { status, error }
                    if REFUSING_STATUSES.contains(&status) =>
                {
                    SendError::Rejected(error.message)
                }
                other => SendError::Backend(BackendError::new(SendFailure::Resend(other))),
            })?;
        let assigned = tokio::time::timeout(ID_LIMIT, self.assigned(&sent.id)).await;
        Ok(Receipt {
            message_id: assigned.unwrap_or_else(|_| {
                tracing::warn!(email = %sent.id, "Resend gave the sent email no Message-ID in time");
                None
            }),
            provider_id: sent.id.to_string(),
        })
    }
}

#[cfg(test)]
mod tests;
