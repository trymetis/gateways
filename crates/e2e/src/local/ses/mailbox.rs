use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use metis_gateway_contract::mail::parse_mail;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::control::{Attachment, EventKind, Sent, Verdict};
use crate::local::mime;

const MESSAGE_ID_HOST: &str = "email.amazonses.com";
const BOUNCE_DIAGNOSTIC: &str = "smtp; 550 5.1.1 user unknown";
const REJECT_REASON: &str = "Bad content";
const DELIVERY_RESPONSE: &str = "250 2.6.0 Message received";

#[derive(Debug, Clone, Deserialize)]
pub struct Mailbox {
    pub messages: Vec<Captured>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Captured {
    pub id: String,
    pub source: String,
    pub raw_data: Option<String>,
    pub subject: Option<String>,
    #[serde(default)]
    pub destination: Destination,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Destination {
    #[serde(default, rename = "ToAddresses")]
    pub to: Vec<String>,
    #[serde(default, rename = "CcAddresses")]
    pub cc: Vec<String>,
    #[serde(default, rename = "BccAddresses")]
    pub bcc: Vec<String>,
}

fn listed(raw: Option<&[u8]>, name: &str, given: &[String]) -> Vec<String> {
    if !given.is_empty() {
        return given.to_vec();
    }
    raw.and_then(|raw| mime::header(raw, name))
        .map_or_else(Vec::new, |list| mime::addresses(&list))
}

fn attachments(raw: &[u8]) -> Vec<Attachment> {
    parse_mail(raw).map_or_else(
        |_| Vec::new(),
        |mail| {
            mail.attachments
                .iter()
                .map(|attachment| Attachment {
                    filename: attachment
                        .filename
                        .as_ref()
                        .map_or_default(|name| name.as_str().to_owned()),
                    media_type: attachment.media_type.as_str().to_owned(),
                    content: STANDARD.encode(&attachment.bytes),
                })
                .collect()
        },
    )
}

impl Captured {
    pub fn raw(&self) -> Option<Vec<u8>> {
        let data = self.raw_data.as_ref()?;
        Some(
            STANDARD
                .decode(data.trim())
                .unwrap_or_else(|_| data.as_bytes().to_vec()),
        )
    }

    fn message_id(&self) -> String {
        format!("<{}@{MESSAGE_ID_HOST}>", self.id)
    }

    pub fn delivered(&self) -> Option<Vec<u8>> {
        let raw = self.raw()?;
        Some(mime::with_message_id(&raw, &self.message_id()))
    }

    pub fn recipients(&self) -> Vec<String> {
        let raw = self.raw();
        let mut all = listed(raw.as_deref(), "to", &self.destination.to);
        all.extend(listed(raw.as_deref(), "cc", &self.destination.cc));
        all.extend(self.destination.bcc.iter().cloned());
        all
    }

    pub fn sent(&self) -> Sent {
        let raw = self.raw();
        Sent {
            id: self.id.clone(),
            message_id: Some(self.message_id()),
            from: self.source.clone(),
            to: listed(raw.as_deref(), "to", &self.destination.to),
            cc: listed(raw.as_deref(), "cc", &self.destination.cc),
            bcc: self.destination.bcc.clone(),
            attachments: raw.as_deref().map_or_default(attachments),
            subject: self
                .subject
                .clone()
                .or_else(|| raw.and_then(|raw| mime::header(&raw, "subject")))
                .unwrap_or_default(),
        }
    }
}

const fn status(failed: bool) -> &'static str {
    if failed { "FAIL" } else { "PASS" }
}

pub fn receipt(
    message_id: &str,
    from: &str,
    recipients: &[String],
    verdict: Verdict,
    function_arn: &str,
) -> Value {
    let spam = verdict == Verdict::Spam;
    let now = Timestamp::now().to_string();
    json!({
        "Records": [{
            "eventSource": "aws:ses",
            "eventVersion": "1.0",
            "ses": {
                "mail": {
                    "timestamp": now,
                    "source": from,
                    "messageId": message_id,
                    "destination": recipients,
                    "headersTruncated": false,
                    "headers": [],
                    "commonHeaders": { "returnPath": from, "from": [from], "to": recipients },
                },
                "receipt": {
                    "timestamp": now,
                    "processingTimeMillis": 41,
                    "recipients": recipients,
                    "spamVerdict": { "status": status(spam) },
                    "virusVerdict": { "status": "PASS" },
                    "spfVerdict": { "status": "PASS" },
                    "dkimVerdict": { "status": "PASS" },
                    "dmarcVerdict": { "status": status(spam) },
                    "action": {
                        "type": "Lambda",
                        "functionArn": function_arn,
                        "invocationType": "Event",
                    },
                },
            },
        }],
    })
}

pub fn sending_event(kind: EventKind, sent: &Sent, tags: &BTreeMap<String, Vec<String>>) -> Value {
    let now = Timestamp::now().to_string();
    let recipients: Vec<&String> = sent.to.iter().chain(&sent.cc).chain(&sent.bcc).collect();
    let mail = json!({
        "timestamp": now,
        "source": sent.from,
        "messageId": sent.id,
        "destination": recipients,
        "tags": tags,
    });
    match kind {
        EventKind::Delivered => json!({
            "eventType": "Delivery",
            "mail": mail,
            "delivery": {
                "timestamp": now,
                "recipients": recipients,
                "processingTimeMillis": 412,
                "smtpResponse": DELIVERY_RESPONSE,
            },
        }),
        EventKind::Bounced => json!({
            "eventType": "Bounce",
            "mail": mail,
            "bounce": {
                "bounceType": "Permanent",
                "bounceSubType": "General",
                "bouncedRecipients": recipients
                    .iter()
                    .map(|address| json!({
                        "emailAddress": mime::address(address),
                        "diagnosticCode": BOUNCE_DIAGNOSTIC,
                    }))
                    .collect::<Vec<_>>(),
                "timestamp": now,
            },
        }),
        EventKind::Failed => json!({
            "eventType": "Reject",
            "mail": mail,
            "reject": { "reason": REJECT_REASON },
        }),
    }
}

#[cfg(test)]
mod tests;
