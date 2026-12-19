use bytes::Bytes;
use jiff::Timestamp;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::headers::date::Date;
use mail_builder::headers::message_id::MessageId as BuiltId;
use metis_gateway_contract::address::{HeaderText, Mailbox};
use metis_gateway_contract::body::MediaType;
use metis_gateway_contract::mail::MessageIdHeader;

#[derive(Debug, thiserror::Error)]
pub enum ComposeError {
    #[error("the message could not be written: {0}")]
    Write(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub filename: HeaderText,
    pub media_type: MediaType,
    pub bytes: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub from: Mailbox,
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    pub bcc: Vec<Mailbox>,
    pub reply_to: Vec<Mailbox>,
    pub subject: HeaderText,
    pub html: Option<String>,
    pub text: Option<String>,
    pub in_reply_to: Option<MessageIdHeader>,
    pub references: Vec<MessageIdHeader>,
    pub attachments: Vec<Attachment>,
    pub message_id: MessageIdHeader,
    pub date: Timestamp,
}

fn address(mailbox: &Mailbox) -> Address<'static> {
    let email = mailbox.address.as_str().to_owned();
    match &mailbox.name {
        Some(name) => Address::new_address(Some(name.as_str().to_owned()), email),
        None => Address::new_address(None::<String>, email),
    }
}

fn list(mailboxes: &[Mailbox]) -> Address<'static> {
    Address::new_list(mailboxes.iter().map(address).collect())
}

fn bare(id: &MessageIdHeader) -> String {
    id.as_str()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_owned()
}

pub fn compose(outgoing: &Outgoing) -> Result<Bytes, ComposeError> {
    let mut builder = MessageBuilder::new()
        .from(address(&outgoing.from))
        .subject(outgoing.subject.as_str().to_owned())
        .message_id(bare(&outgoing.message_id))
        .date(Date::new(outgoing.date.as_second()));
    if !outgoing.to.is_empty() {
        builder = builder.to(list(&outgoing.to));
    }
    if !outgoing.cc.is_empty() {
        builder = builder.cc(list(&outgoing.cc));
    }
    if !outgoing.bcc.is_empty() {
        builder = builder.bcc(list(&outgoing.bcc));
    }
    if !outgoing.reply_to.is_empty() {
        builder = builder.reply_to(list(&outgoing.reply_to));
    }
    if let Some(id) = &outgoing.in_reply_to {
        builder = builder.in_reply_to(bare(id));
    }
    if !outgoing.references.is_empty() {
        builder = builder.references(BuiltId::new_list(outgoing.references.iter().map(bare)));
    }
    if let Some(html) = &outgoing.html {
        builder = builder.html_body(html.clone());
    }
    if let Some(text) = &outgoing.text {
        builder = builder.text_body(text.clone());
    }
    for attachment in &outgoing.attachments {
        builder = builder.attachment(
            attachment.media_type.as_str().to_owned(),
            attachment.filename.as_str().to_owned(),
            attachment.bytes.to_vec(),
        );
    }
    Ok(Bytes::from(builder.write_to_vec()?))
}

#[cfg(test)]
mod tests;
