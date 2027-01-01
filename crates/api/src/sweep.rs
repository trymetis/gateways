use std::num::NonZeroU16;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::account::AccountsError;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::drive::DriveError;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{Mail, MailError};

use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::notify;

const UNUSED_UPLOAD_KEPT: SignedDuration = SignedDuration::from_hours(24);

#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    #[error("the accounts cannot be listed")]
    Accounts(#[from] AccountsError),
    #[error("the old trash and uploads of {0} accounts could not be deleted")]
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
    unused_since: Timestamp,
    mail_before: Option<Timestamp>,
    drive_before: Option<Timestamp>,
) -> Result<(), AccountSweepError> {
    if let Some(mail) = &gateway.mail {
        mail.delete_uploads_before(account, unused_since).await?;
    }
    if let (Some(mail), Some(before)) = (&gateway.mail, mail_before) {
        let messages = empty_mail(gateway, mail.as_ref(), account, before).await?;
        tracing::debug!(account = %account, messages, "an account's old trash and spam were deleted");
    }
    if let (Some(drive), Some(before)) = (&gateway.drive, drive_before) {
        drive.empty_trash(account, Some(before)).await?;
        drive.cancel_uploads_before(account, before).await?;
    }
    Ok(())
}

fn before(now: Timestamp, days: NonZeroU16) -> Timestamp {
    now.saturating_sub(SignedDuration::from_hours(24 * i64::from(days.get())))
        .unwrap_or(Timestamp::MIN)
}

pub async fn sweep(gateway: &Arc<Gateway>) -> Result<(), SweepError> {
    let days = gateway.settings.empty_trash_days;
    let now = gateway.platform.now();
    let unused_since = now
        .saturating_sub(UNUSED_UPLOAD_KEPT)
        .unwrap_or(Timestamp::MIN);
    let mail_before = days.mail.map(|days| before(now, days));
    let drive_before = days.drive.map(|days| before(now, days));
    let accounts = gateway.accounts.list().await?;
    let mut failed = 0;
    for account in accounts.into_iter().filter(|account| !account.deleted) {
        let account = account.identity.id;
        if let Err(error) = empty(gateway, &account, unused_since, mail_before, drive_before).await
        {
            tracing::error!(account = %account, ?error, "an account's old trash and uploads could not be deleted");
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(SweepError::Unfinished(failed));
    }
    tracing::info!(
        mail_days = days.mail,
        drive_days = days.drive,
        "old trash, spam and unfinished uploads were deleted"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
