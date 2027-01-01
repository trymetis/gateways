use metis_gateway_contract::oauth::Authorization;
use metis_gateway_contract::subscription::{Subscription, SubscriptionStore, SubscriptionTarget};

use super::*;
use crate::subscriptions::StoredSubscriptions;
use crate::test_store::{NOW, TestStore, account, id};

const TABLES: [&str; 7] = [
    "oauth_codes",
    "oauth_grants",
    "oauth_access_tokens",
    "oauth_refresh_tokens",
    "oauth_client_tokens",
    "subscriptions",
    "account_tokens",
];

fn laptop() -> AccountToken {
    AccountToken {
        id: id("token-laptop"),
        account: account(),
        name: id("Studio laptop"),
        token: TokenHash::new([7; 32]),
        created_at: NOW.parse().unwrap(),
    }
}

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
    store.create_account_token(laptop()).await.unwrap();
    store
        .create_grant(
            Grant {
                id: id("grant-4"),
                authorization,
                account_token: Some(id("token-laptop")),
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
        (vec![1; 7], vec![0, 0, 0, 0, 0, 0, 1])
    );
}

#[tokio::test]
async fn revoking_a_grant_ends_its_tokens() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store.revoke_grant(&id("grant-4")).await.unwrap();
    assert_eq!(counted(&test_store).await, [1, 0, 0, 0, 1, 1, 1]);
}

#[tokio::test]
async fn revoking_an_account_leaves_the_clients_own_token() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store.revoke_account(&account()).await.unwrap();
    assert_eq!(counted(&test_store).await, [0, 0, 0, 0, 1, 1, 0]);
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
    assert_eq!(counted(&test_store).await, [1, 1, 1, 1, 0, 1, 1]);
}

fn pair(access: u8, refresh: u8) -> TokenPair {
    TokenPair {
        access: TokenHash::new([access; 32]),
        access_expires_at: NOW.parse().unwrap(),
        refresh: TokenHash::new([refresh; 32]),
    }
}

#[tokio::test]
async fn an_account_token_is_found_by_its_hash_and_listed_for_its_account() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    assert_eq!(
        store.account_token(&TokenHash::new([7; 32])).await.unwrap(),
        Some(laptop())
    );
    assert_eq!(
        store.account_token(&TokenHash::new([8; 32])).await.unwrap(),
        None
    );
    assert_eq!(store.account_tokens(&account()).await.unwrap(), [laptop()]);
}

#[tokio::test]
async fn revoking_an_account_token_ends_the_grant_it_signed_in_to_and_names_the_client() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    let clients = store
        .revoke_account_token(&account(), &id("token-laptop"))
        .await
        .unwrap();
    assert_eq!(clients, [id("client-metis")]);
    assert_eq!(counted(&test_store).await, [1, 0, 0, 0, 1, 1, 0]);
}

#[tokio::test]
async fn another_accounts_token_is_not_revoked() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    let refused = store
        .revoke_account_token(&id("account-of-bo"), &id("token-laptop"))
        .await;
    assert!(matches!(
        refused,
        Err(OAuthStoreError::AccountTokenNotFound)
    ));
    assert_eq!(counted(&test_store).await, vec![1; 7]);
}

#[tokio::test]
async fn a_later_browser_sign_in_leaves_the_grant_to_its_account_token() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    store
        .extend_grant(&id("grant-4"), id("mail drive"), None, pair(8, 9))
        .await
        .unwrap();
    store
        .revoke_account_token(&account(), &id("token-laptop"))
        .await
        .unwrap();
    assert_eq!(store.access(&TokenHash::new([8; 32])).await.unwrap(), None);
}

#[tokio::test]
async fn a_grant_follows_the_last_account_token_that_signed_in() {
    let test_store = TestStore::open().await;
    let store = signed_in(&test_store).await;
    let desktop = AccountToken {
        id: id("token-desktop"),
        name: id("Studio desktop"),
        token: TokenHash::new([6; 32]),
        ..laptop()
    };
    store.create_account_token(desktop).await.unwrap();
    store
        .extend_grant(
            &id("grant-4"),
            id("mail drive"),
            Some(&id("token-desktop")),
            pair(8, 9),
        )
        .await
        .unwrap();
    let ended = store
        .revoke_account_token(&account(), &id("token-laptop"))
        .await
        .unwrap();
    assert_eq!(ended, Vec::<ClientId>::new());
    assert!(
        store
            .access(&TokenHash::new([8; 32]))
            .await
            .unwrap()
            .is_some()
    );
}
