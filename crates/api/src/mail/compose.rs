use bytes::Bytes;
use jiff::Timestamp;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::date::Date;
use mail_builder::headers::message_id::MessageId as BuiltId;
use mail_builder::mime::MimePart;
use metis_gateway_contract::address::{HeaderText, Mailbox};
use metis_gateway_contract::body::MediaType;
use metis_gateway_contract::mail::MessageIdHeader;

const INVITATION_FILE: &str = "invite.ics";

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
pub struct Invitation {
    pub method: &'static str,
    pub file: String,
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
    pub invitation: Option<Invitation>,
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

fn alternatives(text: String, invitation: &Invitation) -> MimePart<'static> {
    let calendar = ContentType::new("text/calendar")
        .attribute("method", invitation.method)
        .attribute("charset", "utf-8")
        .attribute("name", INVITATION_FILE);
    MimePart::new(
        "multipart/alternative",
        vec![
            MimePart::new("text/plain", text),
            MimePart::new(calendar, invitation.file.clone()),
        ],
    )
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
    if let Some(invitation) = &outgoing.invitation {
        builder = builder.body(alternatives(
            outgoing.text.clone().unwrap_or_default(),
            invitation,
        ));
        return Ok(Bytes::from(builder.write_to_vec()?));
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
            attachment.bytes.as_ref(),
        );
    }
    Ok(Bytes::from(builder.write_to_vec()?))
}

#[cfg(test)]
mod tests;
