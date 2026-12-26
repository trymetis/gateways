use metis_gateway_contract::oauth::Authorization;
use metis_gateway_contract::subscription::{Subscription, SubscriptionStore, SubscriptionTarget};

use super::*;
use crate::subscriptions::StoredSubscriptions;
use crate::test_store::{NOW, TestStore, account, id};

const TABLES: [&str; 6] = [
    "oauth_codes",
    "oauth_grants",
    "oauth_access_tokens",
    "oauth_refresh_tokens",
    "oauth_client_tokens",
    "subscriptions",
];

async fn signed_in(test_store: &TestStore) -> StoredOAuth {
    let store = StoredOAuth::new(test_store.sql.clone());
    let authorization = Authorization {
        client: id("client-metis"),
        account: account(),
        scopes: id("mail calendar"),
    };
    store
        .save_code(AuthorizationCode {
            code: TokenHash::new([1; 32]),
            authorization: authorization.clone(),
            redirect_uri: id("https://metis.lanternworks.net/api/connect"),
            expires_at: NOW.parse().unwrap(),
        })
        .await
        .unwrap();
    store
        .create_grant(
            Grant {
                id: id("grant-4"),
                authorization,
                created_at: NOW.parse().unwrap(),
            },
            TokenPair {
                access: TokenHash::new([2; 32]),
                access_expires_at: NOW.parse().unwrap(),
                refresh: TokenHash::new([3; 32]),
            },
        )
        .await
        .unwrap();
    store
        .save_client_token(ClientToken {
            token: TokenHash::new([4; 32]),
            access: ClientAccess {
                client: id("client-metis"),
                expires_at: NOW.parse().unwrap(),
            },
        })
        .await
        .unwrap();
    StoredSubscriptions::new(test_store.sql.clone())
        .create(Subscription {
            id: id("subscription-inbox"),
            client: id("client-metis"),
            account: account(),
            target: SubscriptionTarget::Contacts,
            url: id("https://metis.lanternworks.net/api/inbound"),
            expires_at: NOW.parse().unwrap(),
            failing_since: None,
        })
        .await
        .unwrap();
    store
}

async fn counted(test_store: &TestStore) -> Vec<i64> {
    let mut counts = Vec::new();
    for table in TABLES {
        counts.push(test_store.rows(table).await);
    }
    counts
}

#[tokio::test]
async fn deleting_a_client_ends_everything_it_was_given() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    let before = counted(&test_store).await;
    store.delete_client(&id("client-metis")).await.unwrap();
    assert_eq!(
        (before, counted(&test_store).await),
        (vec![1; 6], vec![0; 6])
    );
}

#[tokio::test]
async fn revoking_a_grant_ends_its_tokens() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store.revoke_grant(&id("grant-4")).await.unwrap();
    assert_eq!(counted(&test_store).await, [1, 0, 0, 0, 1, 1]);
}

#[tokio::test]
async fn revoking_an_account_leaves_the_clients_own_token() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store.revoke_account(&account()).await.unwrap();
    assert_eq!(counted(&test_store).await, [0, 0, 0, 0, 1, 1]);
}

#[tokio::test]
async fn a_grant_is_found_by_any_of_its_tokens_and_no_other() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    let rotated = store
        .refresh(
            &TokenHash::new([3; 32]),
            TokenPair {
                access: TokenHash::new([5; 32]),
                access_expires_at: NOW.parse().unwrap(),
                refresh: TokenHash::new([6; 32]),
            },
            NOW.parse().unwrap(),
        )
        .await
        .unwrap();
    assert!(matches!(rotated, Refreshed::Rotated(_)));
    let mut found = Vec::new();
    for token in [1, 2, 3, 4, 5, 6] {
        let grant = store
            .grant_of_token(&TokenHash::new([token; 32]))
            .await
            .unwrap();
        found.push(grant.map(|grant| (grant.id, grant.authorization.account)));
    }
    let grant = Some((id("grant-4"), account()));
    assert_eq!(
        found,
        [
            None,
            grant.clone(),
            grant.clone(),
            None,
            grant.clone(),
            grant
        ]
    );
}

#[tokio::test]
async fn revoking_a_client_token_leaves_the_grant() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store
        .revoke_client_token(&TokenHash::new([4; 32]))
        .await
        .unwrap();
    assert_eq!(counted(&test_store).await, [1, 1, 1, 1, 0, 1]);
}
