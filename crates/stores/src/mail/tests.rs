use metis_gateway_contract::mail::DeliveryStatus;

use super::*;
use crate::studio::{Studio, account, id};

const BUILT: &[u8] = b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@quillfeather.org>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n";

#[test]
fn a_provider_assigned_message_id_replaces_the_built_one() {
    let raw = Bytes::from_static(BUILT);
    let mail = parse_mail(&raw).unwrap();
    let assigned =
        MessageIdHeader::try_from("<0100018e-glaze@eu-west-1.amazonses.com>".to_owned()).unwrap();
    assert_eq!(
        with_message_id(&raw, &mail, &assigned),
        Bytes::from_static(
            b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <0100018e-glaze@eu-west-1.amazonses.com>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n"
        )
    );
}

struct Post;

#[async_trait]
impl Sender for Post {
    async fn send(&self, _: &AccountId, _: &Bytes) -> Result<Receipt, SendError> {
        Ok(Receipt {
            provider_id: Some("send-7".to_owned()),
            message_id: None,
        })
    }
}

fn mail(studio: &Studio, blobs: Arc<dyn BlobStore>) -> StoredMail {
    StoredMail::new(
        studio.sql.clone(),
        blobs,
        studio.platform.clone(),
        Arc::new(Post),
    )
}

fn placed(folder: Folder, received_at: Option<&str>) -> Placement {
    Placement {
        folder,
        read: folder == Folder::Sent,
        starred: false,
        received_at: received_at.map(|at| at.parse().unwrap()),
    }
}

fn reply(number: u8, body: &str) -> Bytes {
    Bytes::from(format!(
        "From: Odile Marchetti <odile@lanternworks.net>\r\n\
         To: ana.rivas@quillfeather.org\r\n\
         Date: Tue, 03 Mar 2026 1{number}:30:00 +0000\r\n\
         Message-ID: <reply-{number}@lanternworks.net>\r\n\
         References: <kiln-7@quillfeather.org>\r\n\
         Subject: Re: Kiln schedule\r\n\
         \r\n\
         {body}\r\n"
    ))
}

fn delivery(status: DeliveryStatus, at: &str) -> Delivery {
    Delivery {
        status,
        detail: None,
        at: at.parse().unwrap(),
    }
}

async fn status_of(mail: &StoredMail, message: &MessageId) -> Option<DeliveryStatus> {
    mail.get(&account(), message)
        .await
        .unwrap()
        .delivery
        .map(|delivery| delivery.status)
}

#[tokio::test]
async fn a_message_that_was_sent_but_not_kept_is_still_sent() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.full_disk());
    assert_eq!(
        mail.send(
            &account(),
            Bytes::from_static(BUILT),
            placed(Folder::Sent, None),
            None
        )
        .await
        .unwrap(),
        Sent {
            message_id_header: id("<kiln-7@quillfeather.org>"),
            id: None,
        }
    );
}

#[tokio::test]
async fn a_sent_copy_does_not_count_as_a_received_one() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.blobs.clone());
    let header = id("<kiln-7@quillfeather.org>");
    let raw = Bytes::from_static(BUILT);
    mail.send(&account(), raw.clone(), placed(Folder::Sent, None), None)
        .await
        .unwrap();
    let before = mail.find_received(&account(), &header).await.unwrap();
    let arrived = placed(Folder::Inbox, Some("2026-03-04T12:00:00Z"));
    let received = mail.store(&account(), raw, arrived, None).await.unwrap();
    assert_eq!(
        (
            before,
            mail.find_received(&account(), &header).await.unwrap()
        ),
        (None, Some(received))
    );
}

#[tokio::test]
async fn a_message_without_a_date_is_dated_by_its_arrival() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.blobs.clone());
    let raw =
        Bytes::from_static(b"From: odile@lanternworks.net\r\nSubject: Rota\r\n\r\nHello.\r\n");
    let arrived = placed(Folder::Inbox, Some("2026-03-04T11:59:58Z"));
    let message = mail.store(&account(), raw, arrived, None).await.unwrap();
    assert_eq!(
        mail.get(&account(), &message)
            .await
            .unwrap()
            .summary
            .date
            .to_string(),
        "2026-03-04T11:59:58Z"
    );
}

#[tokio::test]
async fn an_older_delivery_event_leaves_the_newer_status() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.blobs.clone());
    let raw = Bytes::from_static(BUILT);
    let sent = mail
        .send(&account(), raw, placed(Folder::Sent, None), None)
        .await
        .unwrap()
        .id
        .unwrap();
    let mut seen = Vec::new();
    for (status, at) in [
        (DeliveryStatus::Delivered, "2026-03-04T12:00:09Z"),
        (DeliveryStatus::Sent, "2026-03-04T12:00:01Z"),
        (DeliveryStatus::Bounced, "2026-03-04T12:00:30Z"),
    ] {
        let found = mail
            .record_delivery(&account(), "send-7", delivery(status, at))
            .await
            .unwrap();
        assert_eq!(found.as_ref(), Some(&sent));
        seen.push(status_of(&mail, &sent).await);
    }
    assert_eq!(
        seen,
        [
            Some(DeliveryStatus::Delivered),
            Some(DeliveryStatus::Delivered),
            Some(DeliveryStatus::Bounced),
        ]
    );
}

#[tokio::test]
async fn a_delivery_event_before_the_sent_copy_reaches_it_once_kept() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.blobs.clone());
    let mut early = Vec::new();
    for (status, at) in [
        (DeliveryStatus::Delivered, "2026-03-04T12:00:09Z"),
        (DeliveryStatus::Sent, "2026-03-04T12:00:01Z"),
    ] {
        early.push(
            mail.record_delivery(&account(), "send-7", delivery(status, at))
                .await
                .unwrap(),
        );
    }
    let raw = Bytes::from_static(BUILT);
    let sent = mail
        .send(&account(), raw, placed(Folder::Sent, None), None)
        .await
        .unwrap()
        .id
        .unwrap();
    assert_eq!(
        (early, status_of(&mail, &sent).await),
        (vec![None, None], Some(DeliveryStatus::Delivered))
    );
}

#[tokio::test]
async fn a_conversation_leaves_out_its_trash_and_spam_except_in_those_folders() {
    let studio = Studio::open().await;
    let mail = mail(&studio, studio.blobs.clone());
    for (number, folder, body) in [
        (1, Folder::Inbox, "Noon works."),
        (2, Folder::Archive, "Bring tiles."),
        (3, Folder::Trash, "Forget it."),
        (4, Folder::Spam, "Win a kiln."),
    ] {
        let arrived = placed(folder, Some("2026-03-04T12:00:00Z"));
        mail.store(&account(), reply(number, body), arrived, None)
            .await
            .unwrap();
    }
    let mut seen = Vec::new();
    for folder in [Folder::Inbox, Folder::Trash, Folder::Spam] {
        let page = mail
            .threads(&account(), folder, None, Limit::default())
            .await
            .unwrap();
        for thread in page.items {
            seen.push((thread.messages, thread.unread, thread.snippet));
        }
    }
    let thread = mail
        .list(&account(), Folder::Inbox, None, Limit::default())
        .await
        .unwrap()
        .items[0]
        .thread
        .clone();
    assert_eq!(
        (seen, mail.thread(&account(), &thread).await.unwrap().len()),
        (
            vec![
                (2, 2, "Bring tiles.".to_owned()),
                (1, 1, "Forget it.".to_owned()),
                (1, 1, "Win a kiln.".to_owned()),
            ],
            4
        )
    );
}
