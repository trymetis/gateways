use bytes::Bytes;
use jiff::Timestamp;
use mail_parser::{AddressList, HeaderForm, Message, MessageParser, MessagePart, PartKind};

use super::{
    HeaderBlock, HeaderName, InvalidHeader, MessageBody, MessageHead, MessageHeader,
    MessageIdHeader, Unsubscribe,
};
use crate::address::{EmailAddress, HeaderText, Mailbox};
use crate::body::MediaType;

pub const MAX_BODY_CHARS: usize = 1_000_000;
const SNIPPET_CHARS: usize = 200;
const SNIPPET_SCAN_CHARS: usize = 65_536;
const DEFAULT_MEDIA_TYPE: &str = "text/plain";
const MAX_DATE_MICROSECONDS: u64 = 1 << 53;
const ONE_CLICK: &[u8] = b"List-Unsubscribe=One-Click";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAttachment {
    pub filename: Option<HeaderText>,
    pub media_type: MediaType,
    pub content_id: Option<HeaderText>,
    pub inline: bool,
    pub calendar_method: Option<String>,
    pub bytes: Bytes,
}

impl ParsedAttachment {
    #[must_use]
    pub fn sent_type(&self) -> String {
        self.calendar_method.as_ref().map_or_else(
            || self.media_type.to_string(),
            |method| format!("{}; charset=utf-8; method={method}", self.media_type),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMail {
    pub header_block: HeaderBlock,
    pub head: MessageHead,
    pub body: MessageBody,
    pub attachments: Vec<ParsedAttachment>,
    pub snippet: String,
    pub date: Option<Timestamp>,
    pub message_id_header: Option<MessageIdHeader>,
    pub thread_key: Option<MessageIdHeader>,
    pub unsubscribe: Option<Unsubscribe>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("the bytes are not a mail message")]
    NotMessage,
}

pub fn parse_mail(raw: &[u8]) -> Result<ParsedMail, ParseError> {
    let message = MessageParser::default()
        .parse(raw)
        .ok_or(ParseError::NotMessage)?;
    let from = sender(&message);
    let message_id_header = message.message_id().and_then(bracketed);
    let in_reply_to = id_list(message.in_reply_to());
    let references = id_list(message.references());
    let thread_key = references
        .first()
        .or_else(|| in_reply_to.first())
        .or(message_id_header.as_ref())
        .cloned();
    let html = message
        .html_body()
        .find(|part| matches!(part.kind(), PartKind::Html))
        .and_then(|part| part.text())
        .map(|html| capped(&html));
    let text = message
        .text_body()
        .find(|part| matches!(part.kind(), PartKind::Text))
        .and_then(|part| part.text())
        .map(|text| capped(&text));
    Ok(ParsedMail {
        header_block: header_block(&message),
        head: MessageHead {
            from,
            to: mailboxes(message.to()),
            subject: HeaderText::cleaned(message.subject().unwrap_or_default()),
        },
        snippet: snippet(html.as_deref(), text.as_deref()),
        body: MessageBody {
            cc: mailboxes(message.cc()),
            bcc: mailboxes(message.bcc()),
            reply_to: mailboxes(message.reply_to()),
            html,
            text,
            in_reply_to: in_reply_to.into_iter().next(),
            references,
        },
        attachments: message.attachments().map(attachment).collect(),
        date: date(&message),
        message_id_header,
        thread_key,
        unsubscribe: unsubscribe(&message),
    })
}

pub fn parse_headers(raw: &[u8]) -> Result<HeaderBlock, ParseError> {
    MessageParser::default()
        .parse_headers(raw)
        .map(|message| header_block(&message))
        .ok_or(ParseError::NotMessage)
}

fn header_block(message: &Message<'_>) -> HeaderBlock {
    let root = message.root_part();
    let mut block = HeaderBlock {
        range: root.offset_header()..root.offset_body(),
        headers: Vec::new(),
        invalid: Vec::new(),
    };
    for (index, header) in message.headers().iter().enumerate() {
        let position = u32::try_from(index).unwrap_or(u32::MAX);
        let name_range = header.offset_field()..header.offset_start().saturating_sub(1);
        let raw = header.offset_start()..header.offset_end();
        match HeaderName::try_from(header.raw_name().to_owned()) {
            Ok(name) => {
                let value = header
                    .parse_as(HeaderForm::Text)
                    .value()
                    .as_text()
                    .unwrap_or_default()
                    .to_owned();
                block.headers.push(MessageHeader {
                    position,
                    name,
                    name_range,
                    value,
                    raw,
                });
            }
            Err(reason) => block.invalid.push(InvalidHeader {
                position,
                name_range,
                raw,
                reason,
            }),
        }
    }
    block
}

fn sender(message: &Message<'_>) -> Mailbox {
    ["From", "Sender"]
        .into_iter()
        .flat_map(|name| message.headers().all(name))
        .filter_map(|header| header.value().as_address())
        .flat_map(|list| mailboxes(Some(list)))
        .next()
        .unwrap_or_else(|| Mailbox {
            address: EmailAddress::unknown_sender(),
            name: None,
        })
}

fn date(message: &Message<'_>) -> Option<Timestamp> {
    message
        .headers()
        .all("Date")
        .filter_map(|header| header.value().as_datetime())
        .filter(mail_parser::DateTime::is_valid)
        .filter_map(|date| Timestamp::from_second(date.to_timestamp()).ok())
        .find(|date| date.as_microsecond().unsigned_abs() <= MAX_DATE_MICROSECONDS)
}

fn mailboxes(list: Option<AddressList<'_>>) -> Vec<Mailbox> {
    list.map_or_else(Vec::new, |list| {
        list.mailboxes().filter_map(mailbox).collect()
    })
}

fn mailbox(entry: mail_parser::Mailbox<'_>) -> Option<Mailbox> {
    Some(Mailbox {
        address: entry.address()?.parse::<EmailAddress>().ok()?,
        name: entry
            .name()
            .filter(|name| !name.is_empty())
            .map(HeaderText::cleaned),
    })
}

fn bracketed(id: &str) -> Option<MessageIdHeader> {
    MessageIdHeader::try_from(format!("<{id}>")).ok()
}

fn id_list(list: Option<mail_parser::TextList<'_>>) -> Vec<MessageIdHeader> {
    list.map_or_else(Vec::new, |list| list.iter().filter_map(bracketed).collect())
}

fn capped(text: &str) -> String {
    text.chars().take(MAX_BODY_CHARS).collect()
}

fn snippet(html: Option<&str>, text: Option<&str>) -> String {
    let from_html = html.map_or_else(String::new, |html| {
        let start = body_start(html);
        let scanned: String = html
            .get(start..)
            .unwrap_or(html)
            .chars()
            .take(SNIPPET_SCAN_CHARS)
            .collect();
        preview_line(&mail_parser::html_to_text(&scanned))
    });
    if !from_html.is_empty() {
        return from_html;
    }
    text.map_or_else(String::new, |text| {
        preview_line(&text.chars().take(SNIPPET_SCAN_CHARS).collect::<String>())
    })
}

fn body_start(html: &str) -> usize {
    let bytes = html.as_bytes();
    (0..bytes.len())
        .find(|&at| {
            bytes
                .get(at..at + 5)
                .is_some_and(|tag| tag.eq_ignore_ascii_case(b"<body"))
                && bytes
                    .get(at + 5)
                    .is_some_and(|next| next.is_ascii_whitespace() || *next == b'>')
        })
        .unwrap_or(0)
}

const fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{034F}'
            | '\u{00AD}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{206A}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
    )
}

fn preview_line(value: &str) -> String {
    let visible: String = value.chars().filter(|c| !is_invisible(*c)).collect();
    visible
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(SNIPPET_CHARS)
        .collect()
}

fn attachment(part: MessagePart<'_>) -> ParsedAttachment {
    let media_type = part.content_type().map_or_else(
        || DEFAULT_MEDIA_TYPE.to_owned(),
        |content_type| {
            content_type.subtype().map_or_else(
                || content_type.ctype().to_owned(),
                |subtype| format!("{}/{subtype}", content_type.ctype()),
            )
        },
    );
    let optional_text = |value: Option<&str>| {
        value
            .filter(|value| !value.is_empty())
            .map(HeaderText::cleaned)
    };
    ParsedAttachment {
        filename: optional_text(part.attachment_name()),
        media_type: MediaType::try_from(media_type).unwrap_or_else(|_| MediaType::unknown()),
        content_id: optional_text(part.content_id()),
        inline: part.is_inline(),
        calendar_method: part
            .content_type()
            .and_then(|content_type| {
                content_type
                    .attribute("method")
                    .map(str::to_ascii_uppercase)
            })
            .filter(|method| method.bytes().all(|byte| byte.is_ascii_uppercase())),
        bytes: Bytes::from(part.decoded().into_owned()),
    }
}

fn has_scheme(value: &str, scheme: &str) -> bool {
    value
        .get(..scheme.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
}

fn unsubscribe(message: &Message<'_>) -> Option<Unsubscribe> {
    let list = message.list_unsubscribe()?;
    let mut url = None;
    let mut mailto = None;
    for address in list.mailboxes().filter_map(|entry| entry.address()) {
        if has_scheme(address, "https:") || has_scheme(address, "http:") {
            url.get_or_insert_with(|| address.to_owned());
        } else if has_scheme(address, "mailto:") {
            mailto.get_or_insert_with(|| address.to_owned());
        }
    }
    if url.is_none() && mailto.is_none() {
        return None;
    }
    let one_click = message
        .headers()
        .get("List-Unsubscribe-Post")
        .is_some_and(|header| {
            header
                .raw_value()
                .trim_ascii()
                .eq_ignore_ascii_case(ONE_CLICK)
        });
    Some(Unsubscribe {
        url,
        mailto,
        one_click,
    })
}

#[cfg(test)]
mod tests;
