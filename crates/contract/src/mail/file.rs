use std::ops::Range;

use bytes::{Bytes, BytesMut};

use super::{MessageIdHeader, ParseError, ParsedMail, offset, parse_mail};

const MESSAGE_ID: &str = "message-id";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageFile {
    raw: Bytes,
    mail: ParsedMail,
}

fn spliced(raw: Bytes, replaced: Range<usize>, value: &[u8]) -> Bytes {
    let mut raw = raw.try_into_mut().unwrap_or_else(BytesMut::from);
    let (length, value_end) = (raw.len(), replaced.start + value.len());
    let new_length = value_end + (length - replaced.end);
    raw.resize(length.max(new_length), 0);
    raw.copy_within(replaced.end..length, value_end);
    raw[replaced.start..value_end].copy_from_slice(value);
    raw.truncate(new_length);
    raw.freeze()
}

impl MessageFile {
    pub fn parse(raw: Bytes) -> Result<Self, ParseError> {
        let mail = parse_mail(&raw)?;
        Ok(Self { raw, mail })
    }

    #[must_use]
    pub const fn raw(&self) -> &Bytes {
        &self.raw
    }

    #[must_use]
    pub const fn mail(&self) -> &ParsedMail {
        &self.mail
    }

    #[must_use]
    pub fn with_message_id(mut self, assigned: &MessageIdHeader) -> Self {
        let block = &mut self.mail.header_block;
        let Some(found) = block
            .headers
            .iter_mut()
            .find(|header| header.name.as_str().eq_ignore_ascii_case(MESSAGE_ID))
        else {
            return self;
        };
        let (start, end) = (found.raw.start, found.raw.end);
        let replaced = offset(start)..offset(end);
        let ending = if self
            .raw
            .get(replaced.clone())
            .is_some_and(|value| value.ends_with(b"\r\n"))
        {
            "\r\n"
        } else {
            "\n"
        };
        let value = format!(" {}{ending}", assigned.as_str());
        let new_end = start.saturating_add(u32::try_from(value.len()).unwrap_or(u32::MAX));
        self.raw = spliced(self.raw, replaced, value.as_bytes());

        let moved = |position: &mut u32| {
            if *position >= end {
                *position = (*position - end).saturating_add(new_end);
            }
        };
        assigned.as_str().clone_into(&mut found.value);
        moved(&mut block.range.end);
        let headers = block.headers.iter_mut();
        let invalid = block.invalid.iter_mut();
        for range in headers
            .flat_map(|header| [&mut header.name_range, &mut header.raw])
            .chain(invalid.flat_map(|header| [&mut header.name_range, &mut header.raw]))
        {
            moved(&mut range.start);
            moved(&mut range.end);
        }
        if self.mail.body.references.is_empty() && self.mail.body.in_reply_to.is_none() {
            self.mail.thread_key = Some(assigned.clone());
        }
        self.mail.message_id_header = Some(assigned.clone());
        self
    }
}

#[cfg(test)]
mod tests;
