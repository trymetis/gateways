use async_trait::async_trait;
use bytes::Bytes;
use metis_gateway_contract::address::Mailbox;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{MessageIdHeader, ParseError, ParsedMail, parse_mail};
use metis_gateway_macros::DebugCustom;
use metis_gateway_stores::{Receipt, SendError, Sender};
use worker::js_sys::{Object, Reflect, Uint8Array};
use worker::send::{SendFuture, SendWrapper};
use worker::wasm_bindgen::{JsCast, JsValue};
use worker::{EmailAttachment, SendEmail, SendEmailBuilder};

const PASSED_HEADERS: [&str; 4] = [
    "in-reply-to",
    "references",
    "list-unsubscribe",
    "list-unsubscribe-post",
];
const REFUSING_CODES: [&str; 6] = [
    "E_VALIDATION_ERROR",
    "E_TOO_MANY_RECIPIENTS",
    "E_TOO_MANY_ATTACHMENTS",
    "E_RECIPIENT_NOT_ALLOWED",
    "E_RECIPIENT_PLAN_RESTRICTED",
    "E_CONTENT_TOO_LARGE",
];

const LARGEST_MESSAGE: u64 = 25 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum SendFailure {
    #[error("the message cannot be read")]
    Unparsed(#[source] ParseError),
    #[error("Cloudflare cannot send the message")]
    Cloudflare(#[source] worker::Error),
}

#[derive(DebugCustom)]
#[debug(name_only)]
pub struct WorkerSender {
    email: SendWrapper<SendEmail>,
}

impl WorkerSender {
    pub const fn new(email: SendEmail) -> Self {
        Self {
            email: SendWrapper(email),
        }
    }
}

fn addresses<'a>(mailboxes: impl IntoIterator<Item = &'a Mailbox>) -> Vec<String> {
    mailboxes
        .into_iter()
        .map(|mailbox| mailbox.address.as_str().to_owned())
        .collect()
}

fn headers(mail: &ParsedMail) -> Object {
    let headers = Object::new();
    for header in &mail.header_block.headers {
        let name = header.name.as_str();
        if PASSED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            let _ = Reflect::set(
                &headers,
                &JsValue::from_str(name),
                &JsValue::from_str(&header.value),
            );
        }
    }
    headers
}

fn attachments(mail: &ParsedMail) -> Vec<EmailAttachment> {
    mail.attachments
        .iter()
        .map(|attachment| {
            let filename = attachment
                .filename
                .as_ref()
                .map_or("attachment", |name| name.as_str());
            let content = Uint8Array::from(attachment.bytes.as_ref());
            let media_type = &attachment.sent_type();
            match (&attachment.content_id, attachment.inline) {
                (Some(content_id), true) => EmailAttachment::new_inline_with_typed_array(
                    content_id.as_str().trim_matches(['<', '>']),
                    filename,
                    media_type,
                    &content,
                ),
                _ => {
                    EmailAttachment::new_attachment_with_typed_array(filename, media_type, &content)
                }
            }
        })
        .collect()
}

fn message(mail: &ParsedMail) -> SendEmailBuilder {
    let to = addresses(&mail.head.to);
    let subject = mail.head.subject.as_str();
    let from = &mail.head.from;
    let mut builder = from.name.as_ref().map_or_else(
        || SendEmailBuilder::builder_with_str_and_slice(from.address.as_str(), &to, subject),
        |name| {
            SendEmailBuilder::builder_with_email_address_and_slice(
                &worker::EmailAddress::new(name.as_str(), from.address.as_str()),
                &to,
                subject,
            )
        },
    );
    if !mail.body.cc.is_empty() {
        builder = builder.cc_with_slice(&addresses(&mail.body.cc));
    }
    if !mail.body.bcc.is_empty() {
        builder = builder.bcc_with_slice(&addresses(&mail.body.bcc));
    }
    if let Some(reply_to) = mail.body.reply_to.first() {
        builder = builder.reply_to(reply_to.address.as_str());
    }
    if let Some(text) = &mail.body.text {
        builder = builder.text(text);
    }
    if let Some(html) = &mail.body.html {
        builder = builder.html(html);
    }
    let files = attachments(mail);
    if !files.is_empty() {
        builder = builder.attachments(&files);
    }
    builder.headers(headers(mail).unchecked_ref()).build()
}

fn failure(error: worker::Error) -> SendError {
    match error {
        worker::Error::EmailRecipientSuppressed(reason) => SendError::Rejected(reason),
        worker::Error::UnknownJsError {
            code: Some(code),
            message,
            ..
        } if REFUSING_CODES.contains(&code.as_str()) => SendError::Rejected(message),
        other => SendError::Backend(BackendError::new(SendFailure::Cloudflare(other))),
    }
}

#[async_trait]
impl Sender for WorkerSender {
    fn largest_message(&self) -> u64 {
        LARGEST_MESSAGE
    }

    async fn send(&self, _account: &AccountId, raw: &Bytes) -> Result<Receipt, SendError> {
        let mail =
            parse_mail(raw).map_err(|error| BackendError::new(SendFailure::Unparsed(error)))?;
        let email = self.email.0.clone();
        let sent = SendFuture::new(async move { email.send_with_builder(&message(&mail)).await })
            .await
            .map_err(|error| failure(error.into()))?;
        let id = sent.message_id();
        let bracketed = if id.starts_with('<') {
            id.clone()
        } else {
            format!("<{id}>")
        };
        Ok(Receipt {
            message_id: MessageIdHeader::try_from(bracketed).ok(),
            provider_id: id,
        })
    }
}

#[cfg(test)]
mod tests;
