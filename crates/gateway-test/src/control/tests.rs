use std::net::Ipv4Addr;

use metis_gateway_contract::mail::{Delivery, Folder};
use reqwest::{Client, Method, header};
use serde_json::Value;
use tokio::net::TcpListener;

use super::*;
use crate::test_gateway::{KILN, TestGateway};

struct Caller {
    client: Client,
    base: String,
}

impl Caller {
    async fn new(test_gateway: &TestGateway) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}/control", listener.local_addr().unwrap());
        let router = router(Arc::clone(&test_gateway.gateway), test_gateway.post.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            client: Client::new(),
            base,
        }
    }

    async fn call(&self, method: Method, path: &str, body: &Value) -> (u16, Value) {
        let answer = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let text = answer.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn deliver(&self, verdict: &str) -> (u16, Value) {
        let inbound = json!({
            "raw": STANDARD.encode(KILN),
            "from": "ana@kilnworks.test",
            "recipients": ["odile@kilnworks.test"],
            "verdict": verdict,
        });
        self.call(Method::POST, "/inbound", &inbound).await
    }
}

#[tokio::test]
async fn the_gateway_can_play_every_part_of_a_provider() {
    let caller = Caller::new(&TestGateway::new().await).await;
    assert_eq!(
        caller.call(Method::GET, "/features", &Value::Null).await,
        (
            200,
            json!({
                "verdicts": true,
                "redelivery": true,
                "events": ["delivered", "bounced", "failed"],
            })
        )
    );
}

#[tokio::test]
async fn a_send_is_listed_with_its_attachments() {
    let test_gateway = TestGateway::new().await;
    let caller = Caller::new(&test_gateway).await;
    let ana = test_gateway.account("ana").await;
    test_gateway.send(&ana, KILN).await;
    assert_eq!(
        caller.call(Method::GET, "/sent", &Value::Null).await,
        (
            200,
            json!([{
                "id": "sent-1",
                "message_id": "<kiln-7@kilnworks.test>",
                "from": "ana@kilnworks.test",
                "to": ["odile@kilnworks.test"],
                "cc": ["tomas@lanternworks.net"],
                "bcc": ["ivo+glaze@kilnworks.test"],
                "subject": "Kiln schedule",
                "attachments": [{
                    "filename": "cones.csv",
                    "media_type": "text/csv",
                    "content": "Y29uZSw2",
                }],
            }])
        )
    );
}

#[tokio::test]
async fn spam_from_outside_lands_in_spam() {
    let test_gateway = TestGateway::new().await;
    let caller = Caller::new(&test_gateway).await;
    let odile = test_gateway.account("odile").await;
    assert_eq!(
        caller.deliver("spam").await,
        (200, json!({ "id": "arrived-1" }))
    );
    assert_eq!(test_gateway.listed(&odile, Folder::Spam).await.len(), 1);
    assert_eq!(test_gateway.listed(&odile, Folder::Inbox).await.len(), 0);
}

#[tokio::test]
async fn a_message_delivered_twice_is_stored_once() {
    let test_gateway = TestGateway::new().await;
    let caller = Caller::new(&test_gateway).await;
    let odile = test_gateway.account("odile").await;
    caller.deliver("clean").await;
    let again = caller
        .call(Method::POST, "/inbound/arrived-1/redeliver", &Value::Null)
        .await;
    assert_eq!(again.0, 204);
    assert_eq!(test_gateway.listed(&odile, Folder::Inbox).await.len(), 1);
}

#[tokio::test]
async fn a_bounce_reaches_the_sent_copy_with_its_reason() {
    let test_gateway = TestGateway::new().await;
    let caller = Caller::new(&test_gateway).await;
    let ana = test_gateway.account("ana").await;
    test_gateway.send(&ana, KILN).await;
    let answer = caller
        .call(
            Method::POST,
            "/sent/sent-1/events",
            &json!({ "kind": "bounced" }),
        )
        .await;
    let copy = test_gateway.listed(&ana, Folder::Sent).await.remove(0);
    let copy = test_gateway.mail().get(&ana, &copy.id).await.unwrap();
    let Delivery { status, detail, .. } = copy.delivery.unwrap();
    assert_eq!(
        (answer.0, status, detail.as_deref()),
        (
            204,
            DeliveryStatus::Bounced,
            Some("the mailbox does not exist")
        )
    );
}

#[tokio::test]
async fn an_id_nobody_gave_out_is_not_found() {
    let caller = Caller::new(&TestGateway::new().await).await;
    let event = json!({ "kind": "failed" });
    assert_eq!(
        [
            caller
                .call(Method::POST, "/sent/sent-4/events", &event)
                .await,
            caller
                .call(Method::POST, "/inbound/arrived-4/redeliver", &Value::Null)
                .await,
        ],
        [
            (
                404,
                json!({ "error": "nothing was sent with the id sent-4" })
            ),
            (
                404,
                json!({ "error": "nothing arrived with the id arrived-4" })
            ),
        ]
    );
}
