use metis_gateway_contract::subscription::SubscriptionTarget;

use super::*;
use crate::test_store::{NOW, TestStore, account, id};

const MISSED: &str = "2026-03-04T11:00:00Z";
const EARLIER: &str = "2026-03-04T10:30:00Z";
const LATER: &str = "2026-03-04T11:45:00Z";

async fn watched(test_store: &TestStore) -> StoredSubscriptions {
    let store = StoredSubscriptions::new(test_store.sql.clone());
    store
        .create(Subscription {
            id: id("subscription-inbox"),
            client: id("client-metis"),
            account: account(),
            target: SubscriptionTarget::Contacts,
            url: id("https://metis.lanternworks.net/api/inbound"),
            expires_at: "2026-03-11T12:00:00Z".parse().unwrap(),
            failing_since: None,
        })
        .await
        .unwrap();
    store
}

async fn failing_since(store: &StoredSubscriptions) -> Option<String> {
    store
        .get(&id("client-metis"), &id("subscription-inbox"))
        .await
        .unwrap()
        .failing_since
        .map(|at| at.to_string())
}

#[tokio::test]
async fn the_earliest_missed_change_is_the_failing_time() {
    let test_store = TestStore::open().await;
    let store = watched(&test_store).await;
    for at in [MISSED, EARLIER, LATER] {
        store
            .mark_failing(&id("subscription-inbox"), at.parse().unwrap())
            .await
            .unwrap();
    }
    assert_eq!(failing_since(&store).await, Some(EARLIER.to_owned()));
}

#[tokio::test]
async fn only_the_missed_time_that_was_told_is_cleared() {
    let test_store = TestStore::open().await;
    let store = watched(&test_store).await;
    let subscription = id("subscription-inbox");
    store
        .mark_failing(&subscription, MISSED.parse().unwrap())
        .await
        .unwrap();
    store
        .clear_failing(&subscription, LATER.parse().unwrap())
        .await
        .unwrap();
    let kept = failing_since(&store).await;
    store
        .clear_failing(&subscription, MISSED.parse().unwrap())
        .await
        .unwrap();
    assert_eq!(
        (kept, failing_since(&store).await),
        (Some(MISSED.to_owned()), None)
    );
}

#[tokio::test]
async fn a_calendar_is_watched_whole_or_one_group_of_it() {
    let test_store = TestStore::open().await;
    let store = StoredSubscriptions::new(test_store.sql.clone());
    let scopes = [None, Some(id("work"))];
    for (index, scope) in scopes.iter().enumerate() {
        store
            .create(Subscription {
                id: id(&format!("subscription-{index}")),
                client: id("client-metis"),
                account: account(),
                target: SubscriptionTarget::Calendar(scope.clone()),
                url: id("https://metis.lanternworks.net/api/inbound"),
                expires_at: "2026-03-11T12:00:00Z".parse().unwrap(),
                failing_since: None,
            })
            .await
            .unwrap();
    }
    let mut found = Vec::new();
    for scope in &scopes {
        let targets = [SubscriptionTarget::Calendar(scope.clone())];
        let watchers = store
            .watchers(&account(), &targets, NOW.parse().unwrap())
            .await
            .unwrap();
        found.extend(watchers.into_iter().map(|watcher| watcher.target));
    }
    assert_eq!(found, scopes.map(SubscriptionTarget::Calendar));
}
