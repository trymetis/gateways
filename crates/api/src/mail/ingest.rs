use std::sync::Arc;

use bytes::Bytes;
use metis_gateway_contract::account::{AccountName, AccountsError};
use metis_gateway_contract::address::EmailAddress;
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::id::{AccountId, MessageId};
use metis_gateway_contract::mail::{Folder, MailError, Placement, parse_mail};

use super::created;
use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::metrics;
use crate::notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Spam,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub raw: Bytes,
    pub recipients: Vec<EmailAddress>,
    pub verdict: Verdict,
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IngestReport {
    pub stored: Vec<(AccountId, MessageId)>,
    pub duplicates: Vec<AccountId>,
    pub unparsed: Vec<(AccountId, Option<MessageId>)>,
    pub dropped: Vec<EmailAddress>,
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("this gateway does not serve mail")]
    NotServed,
    #[error(transparent)]
    Accounts(#[from] AccountsError),
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error(transparent)]
    Record(#[from] ApiError),
}

async fn recipient(
    gateway: &Gateway,
    address: &EmailAddress,
) -> Result<Option<AccountId>, IngestError> {
    if !address
        .domain()
        .eq_ignore_ascii_case(gateway.settings.domain.as_str())
    {
        return Ok(None);
    }
    let Ok(name) = address.local().parse::<AccountName>() else {
        return Ok(None);
    };
    let Some(account) = gateway.accounts.find(&name).await? else {
        return Ok(None);
    };
    match gateway.accounts.profile(&account).await {
        Ok(_) => Ok(Some(account)),
        Err(AccountsError::NotFound | AccountsError::Deleted) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub async fn unstored(
    gateway: &Arc<Gateway>,
    recipients: &[EmailAddress],
    provider_id: &str,
) -> Result<bool, IngestError> {
    let store = gateway.mail.as_ref().ok_or(IngestError::NotServed)?;
    for address in recipients {
        if let Some(account) = recipient(gateway, address).await?
            && store
                .find_by_provider_id(&account, provider_id)
                .await?
                .is_none()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub async fn ingest(
    gateway: &Arc<Gateway>,
    incoming: Incoming,
) -> Result<IngestReport, IngestError> {
    let store = gateway.mail.as_ref().ok_or(IngestError::NotServed)?;
    let header = parse_mail(&incoming.raw)
        .ok()
        .and_then(|parsed| parsed.message_id_header);
    let folder = match incoming.verdict {
        Verdict::Clean => Folder::Inbox,
        Verdict::Spam => Folder::Spam,
    };
    let mut report = IngestReport::default();
    let mut seen: Vec<AccountId> = Vec::new();
    for address in incoming.recipients {
        let Some(account) = recipient(gateway, &address).await? else {
            tracing::debug!(recipient = %address, "a received email names no account here");
            metrics::arrival("dropped");
            report.dropped.push(address);
            continue;
        };
        if seen.contains(&account) {
            continue;
        }
        seen.push(account.clone());
        if let Some(provider_id) = &incoming.provider_id
            && store
                .find_by_provider_id(&account, provider_id)
                .await?
                .is_some()
        {
            tracing::debug!(account = %account, "a received email was already stored");
            metrics::arrival("duplicate");
            report.duplicates.push(account);
            continue;
        }
        if let Some(header) = &header
            && store.find_by_message_id(&account, header).await?.is_some()
        {
            tracing::debug!(account = %account, "a received email was already stored");
            metrics::arrival("duplicate");
            report.duplicates.push(account);
            continue;
        }
        let now = gateway.platform.now();
        let placement = Placement {
            folder,
            read: false,
            starred: false,
            received_at: Some(now),
        };
        match store
            .store(
                &account,
                incoming.raw.clone(),
                placement,
                incoming.provider_id.as_deref(),
            )
            .await
        {
            Ok(id) => {
                tracing::info!(account = %account, mail = %id, ?folder, "a received email was stored");
                notify::record(gateway, &account, vec![created(id.clone(), folder, now)]).await?;
                metrics::arrival("stored");
                report.stored.push((account, id));
            }
            Err(MailError::Unparsed { id, reason }) => {
                tracing::warn!(account = %account, mail = ?id, reason = %Chain(&reason), "a received email could not be parsed");
                metrics::arrival("unparsed");
                report.unparsed.push((account, id));
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
