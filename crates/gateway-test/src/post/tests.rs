use metis_gateway_contract::mail::Folder;

use super::*;
use crate::test_gateway::{KILN, TestGateway};

fn emails(list: &[&str]) -> Vec<EmailAddress> {
    list.iter().map(|email| email.parse().unwrap()).collect()
}

async fn delivery(test_gateway: &TestGateway, account: &AccountId) -> Option<Delivery> {
    let copy = test_gateway.listed(account, Folder::Sent).await.remove(0);
    let copy = test_gateway.mail().get(account, &copy.id).await.unwrap();
    copy.delivery
}

#[tokio::test]
async fn a_send_is_kept_as_the_provider_got_it() {
    let test_gateway = TestGateway::new().await;
    let ana = test_gateway.account("ana").await;
    test_gateway.send(&ana, KILN).await;
    assert_eq!(
        test_gateway.post.sent(),
        [Sent {
            id: "sent-1".to_owned(),
            message_id: Some(
                MessageIdHeader::try_from("<kiln-7@kilnworks.test>".to_owned()).unwrap()
            ),
            from: "ana@kilnworks.test".parse().unwrap(),
            to: emails(&["odile@kilnworks.test"]),
            cc: emails(&["tomas@lanternworks.net"]),
            bcc: emails(&["ivo+glaze@kilnworks.test"]),
            subject: "Kiln schedule".to_owned(),
            attachments: vec![SentAttachment {
                filename: "cones.csv".to_owned(),
                media_type: "text/csv".to_owned(),
                content: "Y29uZSw2".to_owned(),
            }],
        }]
    );
}

#[tokio::test]
async fn an_invitation_keeps_the_method_in_its_type() {
    let test_gateway = TestGateway::new().await;
    let ana = test_gateway.account("ana").await;
    test_gateway
        .send(
            &ana,
            b"From: ana@kilnworks.test\r\n\
To: odile@kilnworks.test\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-8@kilnworks.test>\r\n\
Subject: Glaze tasting\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=glaze\r\n\
\r\n\
--glaze\r\n\
Content-Type: text/calendar; charset=utf-8; method=REQUEST\r\n\
Content-Disposition: attachment; filename=\"invite.ics\"\r\n\
\r\n\
BEGIN:VCALENDAR\r\n\
END:VCALENDAR\r\n\
--glaze--\r\n",
        )
        .await;
    let sent = test_gateway.post.sent().remove(0);
    assert_eq!(
        sent.attachments[0].media_type,
        "text/calendar; charset=utf-8; method=REQUEST"
    );
}

#[tokio::test]
async fn a_send_reaches_a_hidden_recipient_here_and_names_them_to_nobody() {
    let mut test_gateway = TestGateway::new().await;
    let ana = test_gateway.account("ana").await;
    let odile = test_gateway.account("odile").await;
    let ivo = test_gateway.account("ivo").await;
    test_gateway.send(&ana, KILN).await;
    let parcel = test_gateway.parcels.recv().await.unwrap();
    let post = test_gateway.post.clone();
    post.carry(&test_gateway.gateway, parcel).await.unwrap();
    for (account, address) in [
        (odile, "odile@kilnworks.test"),
        (ivo, "ivo+glaze@kilnworks.test"),
    ] {
        let arrived = test_gateway.listed(&account, Folder::Inbox).await.remove(0);
        let arrived = test_gateway
            .mail()
            .get(&account, &arrived.id)
            .await
            .unwrap();
        assert_eq!(
            (arrived.delivered_to, arrived.body.bcc),
            (emails(&[address]), Vec::new())
        );
    }
}

#[tokio::test]
async fn a_carried_send_is_reported_delivered() {
    let mut test_gateway = TestGateway::new().await;
    let ana = test_gateway.account("ana").await;
    test_gateway.send(&ana, KILN).await;
    let before = delivery(&test_gateway, &ana).await;
    let parcel = test_gateway.parcels.recv().await.unwrap();
    let post = test_gateway.post.clone();
    post.carry(&test_gateway.gateway, parcel).await.unwrap();
    let after = delivery(&test_gateway, &ana).await;
    assert_ne!(
        before.map(|delivery| delivery.status),
        Some(DeliveryStatus::Delivered)
    );
    assert_eq!(
        after.map(|delivery| delivery.status),
        Some(DeliveryStatus::Delivered)
    );
}
