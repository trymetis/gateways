use ed25519_dalek::{Signature, SigningKey, Verifier};
use futures_executor::block_on;
use metis_gateway_contract::change::ItemChange;
use metis_gateway_contract::mail::Folder;
use serde_json::json;

use super::*;
use crate::fakes::{SEED, at, gateway, id, signed_in_account};

fn watcher(
    fakes: &crate::fakes::Fakes,
    account: &AccountId,
    client: &metis_gateway_contract::id::ClientId,
) {
    fakes.subscriptions.put(Subscription {
        id: id("subscription-inbox"),
        client: client.clone(),
        account: account.clone(),
        target: SubscriptionTarget::Mail(Folder::Inbox),
        url: id("https://metis.lanternworks.net/api/inbound/gateway"),
        expires_at: at("2026-03-11T12:00:00Z"),
        failing_since: Some(at("2026-03-04T11:00:00Z")),
    });
}

fn arrival() -> Change {
    Change::Mail(ItemChange {
        id: id("message-9"),
        kind: LocatedKind::Created(Folder::Inbox),
        at: at("2026-03-04T12:00:00Z"),
    })
}

#[test]
fn a_change_is_sent_signed_and_carries_the_missed_time() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    let post = fakes.platform.posts().pop().unwrap();
    let header = |name: &str| {
        post.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap()
    };
    let signature = header("Metis-Push-Signature");
    let signed = format!(
        "{}.{}",
        header("Metis-Push-Timestamp"),
        String::from_utf8(post.body.to_vec()).unwrap()
    );
    let bytes: [u8; 64] = STANDARD
        .decode(signature.strip_prefix("ed25519=").unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let verified = SigningKey::from_bytes(&SEED)
        .verifying_key()
        .verify(signed.as_bytes(), &Signature::from_bytes(&bytes));
    assert_eq!(
        (
            post.url.to_string(),
            header("Metis-Push-Key"),
            header("Metis-Push-Timestamp"),
            serde_json::from_slice::<serde_json::Value>(&post.body).unwrap(),
            verified.is_ok(),
            fakes.subscriptions.all().first().unwrap().failing_since,
        ),
        (
            "https://metis.lanternworks.net/api/inbound/gateway".to_owned(),
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k".to_owned(),
            "1772625600".to_owned(),
            json!({
                "subscription": "subscription-inbox",
                "account": "account-ana.rivas",
                "resource": "mail",
                "changes": [{
                    "id": "message-9",
                    "kind": "created",
                    "at": "2026-03-04T12:00:00Z",
                    "folder": "inbox",
                    "previousFolder": "inbox",
                }],
                "missedSince": "2026-03-04T11:00:00Z",
            }),
            true,
            None,
        )
    );
}

#[test]
fn a_change_elsewhere_reaches_no_subscription() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    let archived = Change::Mail(ItemChange {
        id: id("message-9"),
        kind: LocatedKind::Created(Folder::Archive),
        at: at("2026-03-04T12:00:00Z"),
    });
    block_on(record(&gateway, &account, vec![archived])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(fakes.platform.posts(), Vec::new());
}

#[test]
fn a_gone_answer_ends_the_subscription() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    fakes.platform.answer(Ok(410));
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(fakes.subscriptions.all(), Vec::new());
}

#[test]
fn a_failed_delivery_keeps_the_first_failing_time() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    fakes.platform.answer(Ok(500));
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(
        fakes.subscriptions.all().first().unwrap().failing_since,
        Some(at("2026-03-04T11:00:00Z"))
    );
}

#[test]
fn a_subscription_without_its_grant_is_ended_unsent() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    let grant = fakes.oauth.grants().first().unwrap().id.clone();
    block_on(metis_gateway_contract::oauth::OAuthStore::revoke_grant(
        fakes.oauth.as_ref(),
        &grant,
    ))
    .unwrap();
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(
        (
            fakes.platform.posts().len(),
            fakes.subscriptions.all().len()
        ),
        (0, 0)
    );
}

#[test]
fn every_change_is_written_to_the_change_log() {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    assert_eq!(fakes.changes.all(), vec![arrival()]);
}

#[test]
fn a_failed_delivery_is_missed_since_its_first_change() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    fakes.platform.answer(Ok(500));
    let earlier = Change::Mail(ItemChange {
        id: id("message-8"),
        kind: LocatedKind::Created(Folder::Inbox),
        at: at("2026-03-04T11:59:59Z"),
    });
    block_on(record(&gateway, &account, vec![arrival(), earlier])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(
        fakes.subscriptions.all().first().unwrap().failing_since,
        Some(at("2026-03-04T11:59:59Z"))
    );
}

#[test]
fn a_delivery_beside_a_failed_one_leaves_it_to_be_told() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    watcher(&fakes, &account, &client);
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    fakes.platform.answer(Ok(500));
    fakes.platform.answer(Ok(200));
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    block_on(record(&gateway, &account, vec![arrival()])).unwrap();
    fakes.platform.run_deferred();
    assert_eq!(
        fakes.subscriptions.all().first().unwrap().failing_since,
        Some(at("2026-03-04T12:00:00Z"))
    );
}

#[test]
fn a_moved_event_reaches_watchers_of_the_calendar_and_of_both_its_groups() {
    let (gateway, fakes) = gateway();
    let (account, client) = signed_in_account(&fakes);
    for name in ["every", "work", "family", "studio"] {
        fakes.subscriptions.put(Subscription {
            id: id(name),
            client: client.clone(),
            account: account.clone(),
            target: SubscriptionTarget::Calendar((name != "every").then(|| id(name))),
            url: id("https://metis.lanternworks.net/api/inbound/gateway"),
            expires_at: at("2026-03-11T12:00:00Z"),
            failing_since: None,
        });
    }
    let moved = Change::Calendar(ItemChange {
        id: id("event-9"),
        kind: LocatedKind::Updated {
            location: id("work"),
            previous: id("family"),
        },
        at: at("2026-03-04T12:00:00Z"),
    });
    block_on(record(&gateway, &account, vec![moved])).unwrap();
    fakes.platform.run_deferred();
    let mut told: Vec<_> = fakes
        .platform
        .posts()
        .iter()
        .map(|request| {
            let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            body["subscription"].as_str().unwrap().to_owned()
        })
        .collect();
    told.sort();
    assert_eq!(told, ["every", "family", "work"]);
}
