use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use metis_gateway_api::{Gateway, Incoming, IngestError, Verdict, ingest};
use metis_gateway_contract::address::{EmailAddress, Mailbox};
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{
    Delivery, DeliveryStatus, MailError, MessageIdHeader, ParseError, ParsedMail, parse_mail,
};
use metis_gateway_stores::{Receipt, SendError, Sender, without_blind_copies};
use serde::Serialize;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const LARGEST_MESSAGE: u64 = 40_000_000;

#[derive(Debug, thiserror::Error)]
enum SendFailure {
    #[error("the message cannot be read")]
    Unparsed(#[source] ParseError),
    #[error("the gateway is stopping")]
    Stopping,
}

#[derive(Debug, thiserror::Error)]
pub enum PostError {
    #[error("nothing was sent with the id {0}")]
    NotSent(String),
    #[error("nothing arrived with the id {0}")]
    NotArrived(String),
    #[error(transparent)]
    Ingest(#[from] IngestError),
    #[error(transparent)]
    Mail(#[from] MailError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SentAttachment {
    pub filename: String,
    pub media_type: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sent {
    pub id: String,
    pub message_id: Option<MessageIdHeader>,
    pub from: EmailAddress,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub attachments: Vec<SentAttachment>,
}

#[derive(Debug, Default)]
struct Kept {
    sent: Vec<(AccountId, Sent)>,
    arrived: Vec<Incoming>,
}

impl Kept {
    fn arrive(
        &mut self,
        raw: Bytes,
        recipients: Vec<EmailAddress>,
        verdict: Verdict,
    ) -> (String, Incoming) {
        let id = format!("arrived-{}", self.arrived.len() + 1);
        let incoming = Incoming {
            raw,
            recipients,
            verdict,
            provider_id: Some(id.clone()),
        };
        self.arrived.push(incoming.clone());
        (id, incoming)
    }
}

#[derive(Debug)]
pub struct Parcel {
    account: AccountId,
    id: String,
    raw: Bytes,
    recipients: Vec<EmailAddress>,
}

#[derive(Debug, Clone)]
pub struct Post {
    kept: Arc<Mutex<Kept>>,
    parcels: UnboundedSender<Parcel>,
}

fn addresses(mailboxes: &[Mailbox]) -> Vec<EmailAddress> {
    mailboxes
        .iter()
        .map(|mailbox| mailbox.address.clone())
        .collect()
}

fn attachments(mail: &ParsedMail) -> Vec<SentAttachment> {
    mail.attachments
        .iter()
        .map(|file| SentAttachment {
            filename: file
                .filename
                .as_ref()
                .map_or_default(|name| name.as_str().to_owned()),
            media_type: file.sent_type(),
            content: STANDARD.encode(&file.bytes),
        })
        .collect()
}

impl Post {
    pub fn new() -> (Self, UnboundedReceiver<Parcel>) {
        let (parcels, receiver) = unbounded_channel();
        let post = Self {
            kept: Arc::default(),
            parcels,
        };
        (post, receiver)
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.kept()
            .sent
            .iter()
            .map(|(_, sent)| sent.clone())
            .collect()
    }

    pub async fn deliver(
        &self,
        gateway: &Arc<Gateway>,
        raw: Bytes,
        recipients: Vec<EmailAddress>,
        verdict: Verdict,
    ) -> Result<String, PostError> {
        let (id, incoming) = self.kept().arrive(raw, recipients, verdict);
        ingest(gateway, incoming).await?;
        Ok(id)
    }

    pub async fn redeliver(&self, gateway: &Arc<Gateway>, id: &str) -> Result<(), PostError> {
        let incoming = self
            .kept()
            .arrived
            .iter()
            .find(|incoming| incoming.provider_id.as_deref() == Some(id))
            .cloned()
            .ok_or_else(|| PostError::NotArrived(id.to_owned()))?;
        ingest(gateway, incoming).await?;
        Ok(())
    }

    pub async fn report(
        &self,
        gateway: &Arc<Gateway>,
        id: &str,
        status: DeliveryStatus,
        detail: Option<String>,
    ) -> Result<(), PostError> {
        let account = self
            .kept()
            .sent
            .iter()
            .find(|(_, sent)| sent.id == id)
            .map(|(account, _)| account.clone())
            .ok_or_else(|| PostError::NotSent(id.to_owned()))?;
        let mail = gateway.mail.as_ref().ok_or(IngestError::NotServed)?;
        let delivery = Delivery {
            status,
            detail,
            at: gateway.platform.now(),
        };
        mail.record_delivery(&account, id, delivery).await?;
        Ok(())
    }

    async fn carry(&self, gateway: &Arc<Gateway>, parcel: Parcel) -> Result<(), PostError> {
        let Parcel {
            account,
            id,
            raw,
            recipients,
        } = parcel;
        self.deliver(gateway, raw, recipients, Verdict::Clean)
            .await?;
        self.report(gateway, &id, DeliveryStatus::Delivered, None)
            .await?;
        tracing::info!(account = %account, sent = id, "a sent email was delivered");
        Ok(())
    }

    pub async fn run(self, gateway: Arc<Gateway>, mut parcels: UnboundedReceiver<Parcel>) {
        while let Some(parcel) = parcels.recv().await {
            if let Err(error) = self.carry(&gateway, parcel).await {
                tracing::error!(error = %Chain(&error), "a sent email could not be delivered");
            }
        }
    }
}

#[async_trait]
impl Sender for Post {
    fn largest_message(&self) -> u64 {
        LARGEST_MESSAGE
    }

    async fn send(&self, account: &AccountId, raw: &Bytes) -> Result<Receipt, SendError> {
        let mail =
            parse_mail(raw).map_err(|error| BackendError::new(SendFailure::Unparsed(error)))?;
        let id = {
            let mut kept = self.kept();
            let id = format!("sent-{}", kept.sent.len() + 1);
            kept.sent.push((
                account.clone(),
                Sent {
                    id: id.clone(),
                    message_id: mail.message_id_header.clone(),
                    from: mail.head.from.address.clone(),
                    to: addresses(&mail.head.to),
                    cc: addresses(&mail.body.cc),
                    bcc: addresses(&mail.body.bcc),
                    subject: mail.head.subject.as_str().to_owned(),
                    attachments: attachments(&mail),
                },
            ));
            id
        };
        let recipients = [&mail.head.to, &mail.body.cc, &mail.body.bcc]
            .into_iter()
            .flat_map(|mailboxes| addresses(mailboxes))
            .collect();
        self.parcels
            .send(Parcel {
                account: account.clone(),
                id: id.clone(),
                raw: Bytes::from(without_blind_copies(raw, &mail)),
                recipients,
            })
            .map_err(|_| BackendError::new(SendFailure::Stopping))?;
        Ok(Receipt {
            provider_id: id,
            message_id: None,
        })
    }
}

#[cfg(test)]
mod tests;
