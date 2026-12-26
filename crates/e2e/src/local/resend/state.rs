use std::collections::{BTreeMap, HashMap};

use bytes::Bytes;

use super::account::Account;
use crate::local::mime::Attachment;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    #[error("no received email has the id {0}")]
    UnknownCursor(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentEmail {
    pub id: String,
    pub message_id: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: Vec<String>,
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
    pub tags: BTreeMap<String, String>,
    pub headers: Vec<(String, String)>,
    pub created_at: String,
    pub last_event: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedEmail {
    pub id: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub reply_to: Vec<String>,
    pub received_for: Vec<String>,
    pub subject: String,
    pub message_id: String,
    pub headers: BTreeMap<String, String>,
    pub dmarc: &'static str,
    pub raw: Bytes,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cursor {
    Start,
    After(String),
    Before(String),
}

#[derive(Debug, Default)]
pub struct State {
    pub account: Account,
    pub sent: Vec<SentEmail>,
    pub raw: HashMap<String, Bytes>,
    pub received: Vec<ReceivedEmail>,
    pub idempotent: HashMap<String, String>,
}

impl State {
    pub fn sent(&self, id: &str) -> Option<&SentEmail> {
        self.sent.iter().find(|email| email.id == id)
    }

    pub fn sent_mut(&mut self, id: &str) -> Option<&mut SentEmail> {
        self.sent.iter_mut().find(|email| email.id == id)
    }

    pub fn mark(&mut self, id: &str, last_event: &'static str) -> Option<SentEmail> {
        let email = self.sent_mut(id)?;
        email.last_event = last_event;
        Some(email.clone())
    }

    pub fn raw_of(&self, id: &str) -> Option<Bytes> {
        self.raw.get(id).cloned()
    }

    pub fn received(&self, id: &str) -> Option<&ReceivedEmail> {
        self.received.iter().find(|email| email.id == id)
    }

    pub fn page(
        &self,
        limit: usize,
        cursor: &Cursor,
    ) -> Result<(Vec<&ReceivedEmail>, bool), PageError> {
        let newest: Vec<&ReceivedEmail> = self.received.iter().rev().collect();
        let position = |id: &str| {
            newest
                .iter()
                .position(|email| email.id == id)
                .ok_or_else(|| PageError::UnknownCursor(id.to_owned()))
        };
        Ok(match cursor {
            Cursor::Start => (
                newest.iter().take(limit).copied().collect(),
                newest.len() > limit,
            ),
            Cursor::After(id) => {
                let rest = newest.get(position(id)? + 1..).unwrap_or_default();
                (
                    rest.iter().take(limit).copied().collect(),
                    rest.len() > limit,
                )
            }
            Cursor::Before(id) => {
                let end = position(id)?;
                let start = end.saturating_sub(limit);
                (
                    newest.get(start..end).unwrap_or_default().to_vec(),
                    start > 0,
                )
            }
        })
    }
}

#[cfg(test)]
mod tests;
