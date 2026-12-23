use metis_gateway_contract::oauth::Authorization;
use metis_gateway_contract::subscription::{Subscription, SubscriptionStore, SubscriptionTarget};

use super::*;
use crate::studio::{NOW, Studio, account, id};
use crate::subscriptions::StoredSubscriptions;

const TABLES: [&str; 6] = [
    "oauth_codes",
    "oauth_grants",
    "oauth_access_tokens",
    "oauth_refresh_tokens",
    "oauth_client_tokens",
    "subscriptions",
];

async fn signed_in(studio: &Studio) -> StoredOAuth {
    let store = StoredOAuth::new(studio.sql.clone());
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
    StoredSubscriptions::new(studio.sql.clone())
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

async fn counted(studio: &Studio) -> Vec<i64> {
    let mut counts = Vec::new();
    for table in TABLES {
        counts.push(studio.rows(table).await);
    }
    counts
}

#[tokio::test]
async fn deleting_a_client_ends_everything_it_was_given() {
    let studio = Studio::open().await;
    let store = signed_in(&studio).await;
    let before = counted(&studio).await;
    store.delete_client(&id("client-metis")).await.unwrap();
    assert_eq!((before, counted(&studio).await), (vec![1; 6], vec![0; 6]));
}

#[tokio::test]
async fn revoking_a_grant_ends_its_tokens() {
    let studio = Studio::open().await;
    let store = signed_in(&studio).await;
    store.revoke_grant(&id("grant-4")).await.unwrap();
    assert_eq!(counted(&studio).await, [1, 0, 0, 0, 1, 1]);
}

#[tokio::test]
async fn revoking_an_account_leaves_the_clients_own_token() {
    let studio = Studio::open().await;
    let store = signed_in(&studio).await;
    store.revoke_account(&account()).await.unwrap();
    assert_eq!(counted(&studio).await, [0, 0, 0, 0, 1, 1]);
}
