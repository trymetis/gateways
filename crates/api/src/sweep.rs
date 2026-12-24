use std::sync::Arc;

use jiff::Timestamp;
use metis_gateway_contract::account::AccountsError;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::drive::DriveError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{Mail, MailError};

use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::notify;

#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    #[error("the accounts cannot be listed")]
    Accounts(#[from] AccountsError),
    #[error("the trash of {0} accounts could not be emptied")]
    Unfinished(usize),
}

#[derive(Debug, thiserror::Error)]
enum AccountSweepError {
    #[error(transparent)]
    Mail(#[from] MailError),
    #[error(transparent)]
    Drive(#[from] DriveError),
    #[error(transparent)]
    Record(#[from] ApiError),
}

async fn empty_mail(
    gateway: &Arc<Gateway>,
    store: &dyn Mail,
    account: &AccountId,
    before: Timestamp,
) -> Result<usize, AccountSweepError> {
    let mut emptied = 0;
    loop {
        let deleted = store.empty_trash(account, before).await?;
        if deleted.is_empty() {
            return Ok(emptied);
        }
        emptied += deleted.len();
        let at = gateway.platform.now();
        let changes = deleted
            .into_iter()
            .map(|gone| {
                Change::Mail(ItemChange {
                    id: gone.id,
                    kind: LocatedKind::Deleted(gone.folder),
                    at,
                })
            })
            .collect();
        notify::record(gateway, account, changes).await?;
    }
}

async fn empty(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    before: Timestamp,
) -> Result<(), AccountSweepError> {
    if let Some(mail) = &gateway.mail {
        let messages = empty_mail(gateway, mail.as_ref(), account, before).await?;
        tracing::debug!(account = %account, messages, "an account's old trash and spam were deleted");
    }
    if let Some(drive) = &gateway.drive {
        drive.empty_trash(account, Some(before)).await?;
    }
    Ok(())
}

pub async fn sweep(gateway: &Arc<Gateway>) -> Result<(), SweepError> {
    let Some(lifetime) = gateway.settings.trash_lifetime else {
        return Ok(());
    };
    let before = gateway
        .platform
        .now()
        .saturating_sub(lifetime)
        .unwrap_or(Timestamp::MIN);
    let accounts = gateway.accounts.list().await?;
    let mut failed = 0;
    for account in accounts.into_iter().filter(|account| !account.deleted) {
        let account = account.identity.id;
        if let Err(error) = empty(gateway, &account, before).await {
            tracing::error!(account = %account, ?error, "an account's old trash could not be deleted");
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(SweepError::Unfinished(failed));
    }
    tracing::info!(before = %before, "everything trashed or marked as spam before then was deleted");
    Ok(())
}

#[cfg(test)]
mod tests;
