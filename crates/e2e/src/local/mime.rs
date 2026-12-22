use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address;
use mail_builder::headers::raw::Raw;

use crate::control;

const MESSAGE_ID: &str = "Message-ID";

#[derive(Debug, thiserror::Error)]
pub enum MimeError {
    #[error("the message cannot be written: {0}")]
    Write(#[source] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub content: Vec<u8>,
    pub filename: Option<String>,
    pub content_type: String,
    pub content_id: Option<String>,
}

impl Attachment {
    pub fn captured(&self) -> control::Attachment {
        control::Attachment {
            filename: self.filename.clone().unwrap_or_default(),
            media_type: self.content_type.clone(),
            content: STANDARD.encode(&self.content),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Outgoing<'a> {
    pub from: &'a str,
    pub to: &'a [String],
    pub cc: &'a [String],
    pub reply_to: &'a [String],
    pub subject: &'a str,
    pub headers: &'a [(String, String)],
    pub text: Option<&'a str>,
    pub html: Option<&'a str>,
    pub attachments: &'a [Attachment],
}

pub fn mailbox(value: &str) -> (Option<String>, String) {
    let value = value.trim();
    match (value.rfind('<'), value.ends_with('>')) {
        (Some(open), true) => {
            let address = value
                .get(open + 1..value.len() - 1)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let name = value.get(..open).unwrap_or_default().trim();
            let name = name
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .map_or_else(
                    || name.to_owned(),
                    |inner| inner.replace("\\\"", "\"").replace("\\\\", "\\"),
                );
            ((!name.is_empty()).then_some(name), address)
        }
        _ => (None, value.to_owned()),
    }
}

pub fn address(value: &str) -> String {
    mailbox(value).1
}

fn address_of(value: &str) -> Address<'static> {
    let (name, email) = mailbox(value);
    Address::new_address(name, email)
}

fn list(values: &[String]) -> Address<'static> {
    Address::new_list(values.iter().map(|value| address_of(value)).collect())
}

pub fn render(message: &Outgoing<'_>) -> Result<Vec<u8>, MimeError> {
    let mut builder = MessageBuilder::new()
        .from(address_of(message.from))
        .to(list(message.to))
        .subject(message.subject.to_owned());
    if !message.cc.is_empty() {
        builder = builder.cc(list(message.cc));
    }
    if !message.reply_to.is_empty() {
        builder = builder.reply_to(list(message.reply_to));
    }
    for (name, value) in message.headers {
        let name = if name.eq_ignore_ascii_case(MESSAGE_ID) {
            MESSAGE_ID.to_owned()
        } else {
            name.clone()
        };
        builder = builder.header(name, Raw::new(value.clone()));
    }
    if let Some(text) = message.text {
        builder = builder.text_body(text.to_owned());
    }
    if let Some(html) = message.html {
        builder = builder.html_body(html.to_owned());
    }
    for attachment in message.attachments {
        let content_type = attachment.content_type.clone();
        builder = match &attachment.content_id {
            Some(content_id) => {
                builder.inline(content_type, content_id.clone(), attachment.content.clone())
            }
            None => builder.attachment(
                content_type,
                attachment
                    .filename
                    .clone()
                    .unwrap_or_else(|| "attachment".to_owned()),
                attachment.content.clone(),
            ),
        };
    }
    builder.write_to_vec().map_err(MimeError::Write)
}

fn block(raw: &[u8]) -> &[u8] {
    let end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .or_else(|| raw.windows(2).position(|window| window == b"\n\n"))
        .unwrap_or(raw.len());
    raw.get(..end).unwrap_or_default()
}

pub fn headers(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(block(raw)).into_owned();
    let mut found: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = found.last_mut() {
                value.push_str(line);
            }
        } else if let Some((name, value)) = line.split_once(':') {
            found.push((name.trim().to_owned(), value.to_owned()));
        }
    }
    found
        .into_iter()
        .map(|(name, value)| (name, value.trim().to_owned()))
        .collect()
}

pub fn with_message_id(raw: &[u8], id: &str) -> Vec<u8> {
    let end = block(raw).len();
    let ending = if raw.get(end..).is_some_and(|rest| rest.starts_with(b"\r\n")) {
        2
    } else {
        1
    };
    let (head, body) = raw.split_at(raw.len().min(end + ending));
    let mut replaced = format!("{MESSAGE_ID}: {id}\r\n").into_bytes();
    let mut dropping = false;
    for line in head.split_inclusive(|byte| *byte == b'\n') {
        if !line.starts_with(b" ") && !line.starts_with(b"\t") {
            dropping = line.split(|byte| *byte == b':').next().is_some_and(|name| {
                name.trim_ascii()
                    .eq_ignore_ascii_case(MESSAGE_ID.as_bytes())
            });
        }
        if !dropping {
            replaced.extend_from_slice(line);
        }
    }
    replaced.extend_from_slice(body);
    replaced
}

pub fn header(raw: &[u8], name: &str) -> Option<String> {
    headers(raw)
        .into_iter()
        .find(|(found, _)| found.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

pub fn addresses(list: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut current = String::new();
    let (mut quoted, mut angled) = (false, false);
    for character in list.chars() {
        match character {
            '"' => quoted = !quoted,
            '<' if !quoted => angled = true,
            '>' if !quoted => angled = false,
            ',' if !quoted && !angled => {
                items.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    items.push(current);
    items
        .iter()
        .map(|item| address(item))
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
mod tests;
