use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use ed25519_dalek::Signer;
use jiff::{SignedDuration, Timestamp};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::change::{Change, LocatedKind};
use metis_gateway_contract::id::{AccountId, SubscriptionId};
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::platform::OutboundRequest;
use metis_gateway_contract::subscription::{Subscription, SubscriptionTarget};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::gateway::Gateway;
use crate::metrics;
use crate::wire::ChangeItem;

pub const MAX_CHANGES_PER_NOTIFICATION: usize = 100;
pub const NOTIFICATION_TIMEOUT: SignedDuration = SignedDuration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("no signing key is configured")]
struct NoSigningKey;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub subscription: SubscriptionId,
    pub account: AccountId,
    pub resource: Resource,
    pub changes: Vec<ChangeItem>,
    #[schema(required)]
    pub missed_since: Option<Timestamp>,
}

fn pair<L: Clone>(kind: &LocatedKind<L>) -> [L; 2] {
    match kind {
        LocatedKind::Created(location) | LocatedKind::Deleted(location) => {
            [location.clone(), location.clone()]
        }
        LocatedKind::Updated { location, previous } => [location.clone(), previous.clone()],
    }
}

fn targets(change: &Change) -> Vec<SubscriptionTarget> {
    let mut targets: Vec<SubscriptionTarget> = match change {
        Change::Mail(change) => pair(&change.kind)
            .into_iter()
            .map(SubscriptionTarget::Mail)
            .collect(),
        Change::Drive(change) => pair(&change.kind)
            .into_iter()
            .map(SubscriptionTarget::Drive)
            .collect(),
        Change::Calendar(change) => std::iter::once(None)
            .chain(pair(&change.kind).map(Some))
            .map(SubscriptionTarget::Calendar)
            .collect(),
        Change::Contacts(_) => vec![SubscriptionTarget::Contacts],
    };
    targets.dedup();
    targets
}

pub async fn record(
    gateway: &Arc<Gateway>,
    account: &AccountId,
    changes: Vec<Change>,
) -> Result<(), ApiError> {
    if changes.is_empty() {
        return Ok(());
    }
    for change in &changes {
        gateway.changes.record(account, change.clone()).await?;
    }
    let mut wanted: Vec<SubscriptionTarget> = Vec::new();
    for target in changes.iter().flat_map(targets) {
        if !wanted.contains(&target) {
            wanted.push(target);
        }
    }
    let watchers = gateway
        .subscriptions
        .watchers(account, &wanted, gateway.platform.now())
        .await?;
    for subscription in watchers {
        let relevant: Vec<ChangeItem> = changes
            .iter()
            .filter(|change| targets(change).contains(&subscription.target))
            .cloned()
            .map(ChangeItem::from)
            .collect();
        for batch in relevant.chunks(MAX_CHANGES_PER_NOTIFICATION) {
            let task = deliver(Arc::clone(gateway), subscription.clone(), batch.to_vec());
            gateway.platform.defer(Box::pin(task));
        }
    }
    Ok(())
}

pub fn signature_header(
    gateway: &Gateway,
    timestamp: i64,
    body: &[u8],
) -> Option<(String, String)> {
    let pair = gateway.settings.signing_keys.current()?;
    let mut signed = format!("{timestamp}.").into_bytes();
    signed.extend_from_slice(body);
    let signature = pair.key.sign(&signed);
    Some((
        pair.id.clone(),
        format!("ed25519={}", STANDARD.encode(signature.to_bytes())),
    ))
}

async fn deliver(gateway: Arc<Gateway>, subscription: Subscription, changes: Vec<ChangeItem>) {
    if let Err(error) = try_deliver(&gateway, &subscription, changes).await {
        tracing::warn!(subscription = %subscription.id, error = error.message(), "a notification was not delivered");
    }
}

async fn try_deliver(
    gateway: &Gateway,
    subscription: &Subscription,
    changes: Vec<ChangeItem>,
) -> Result<(), ApiError> {
    let granted = gateway
        .oauth
        .grant(&subscription.client, &subscription.account)
        .await?
        .is_some_and(|grant| {
            grant
                .authorization
                .scopes
                .contains(subscription.target.resource().into())
        });
    if !granted {
        gateway
            .subscriptions
            .delete(&subscription.client, &subscription.id)
            .await?;
        tracing::info!(subscription = %subscription.id, "a subscription ended, its grant being gone");
        return Ok(());
    }
    let first_missed = changes.iter().map(ChangeItem::at).min();
    let body = serde_json::to_vec(&Notification {
        subscription: subscription.id.clone(),
        account: subscription.account.clone(),
        resource: subscription.target.resource(),
        changes,
        missed_since: subscription.failing_since,
    })
    .map_err(|error| ApiError::unavailable(&error))?;
    let now = gateway.platform.now();
    let timestamp = now.as_second();
    let Some((key_id, signature)) = signature_header(gateway, timestamp, &body) else {
        return Err(ApiError::unavailable(&NoSigningKey));
    };
    let outcome = gateway
        .platform
        .post(OutboundRequest {
            url: subscription.url.clone(),
            headers: vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("Metis-Push-Key".to_owned(), key_id),
                ("Metis-Push-Timestamp".to_owned(), timestamp.to_string()),
                ("Metis-Push-Signature".to_owned(), signature),
            ],
            body: Bytes::from(body),
            timeout: NOTIFICATION_TIMEOUT,
        })
        .await;
    match outcome {
        Ok(response) if (200..300).contains(&response.status) => {
            tracing::debug!(subscription = %subscription.id, "a notification was delivered");
            metrics::notification("delivered");
            if let Some(told) = subscription.failing_since {
                gateway
                    .subscriptions
                    .clear_failing(&subscription.id, told)
                    .await?;
            }
        }
        Ok(response) if response.status == 410 => {
            tracing::info!(subscription = %subscription.id, "the subscriber ended a subscription");
            metrics::notification("gone");
            gateway
                .subscriptions
                .delete(&subscription.client, &subscription.id)
                .await?;
        }
        failed => {
            match failed {
                Ok(response) => {
                    tracing::warn!(subscription = %subscription.id, status = response.status, "a notification was refused");
                }
                Err(error) => {
                    tracing::warn!(subscription = %subscription.id, error = %Chain(&error), "a notification could not be sent");
                }
            }
            metrics::notification("failed");
            gateway
                .subscriptions
                .mark_failing(&subscription.id, first_missed.unwrap_or(now))
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
