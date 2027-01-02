use metis_gateway_blob::BlobError;
use metis_gateway_contract::mail::{DeletedMarker, DeliveryStatus};
use metis_gateway_contract::search::parse_search;
use metis_gateway_db::{Database, Statement};

use super::*;
use crate::settings::StorageSettings;
use crate::test_store::{NOW, TestStore, account, id};

const BUILT: &[u8] = b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@quillfeather.org>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n";

#[test]
fn a_delivered_message_loses_every_blind_copy_header_and_nothing_else() {
    let raw: &[u8] = b"From: ana.rivas@quillfeather.org\r\n\
Bcc: tomas@lanternworks.net,\r\n\
\x20ivo@lanternworks.net\r\n\
To: odile@lanternworks.net\r\n\
BCC: mira@lanternworks.net\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Bcc: this line is text.\r\n";
    assert_eq!(
        without_blind_copies(&file(Bytes::from_static(raw))),
        b"From: ana.rivas@quillfeather.org\r\n\
To: odile@lanternworks.net\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Bcc: this line is text.\r\n"
    );
}

fn file(raw: Bytes) -> MessageFile {
    MessageFile::parse(raw).unwrap()
}

struct Post;

#[async_trait]
impl Sender for Post {
    fn largest_message(&self) -> u64 {
        7800
    }

    async fn send(&self, _: &AccountId, _: &MessageFile) -> Result<Receipt, SendError> {
        Ok(Receipt {
            provider_id: "send-7".to_owned(),
            message_id: None,
        })
    }
}

fn uploads(blobs: Arc<dyn BlobStore>) -> Uploads {
    let settings = StorageSettings::from_vars(&std::collections::HashMap::new()).unwrap();
    Uploads::new(blobs, &settings, 33_554_432).unwrap()
}

fn mail(test_store: &TestStore, blobs: Arc<dyn BlobStore>) -> StoredMail {
    StoredMail::new(
        test_store.sql.clone(),
        uploads(blobs),
        test_store.platform.clone(),
        Arc::new(Post),
    )
}

fn placed(folder: Folder, received_at: Option<&str>) -> Placement {
    Placement {
        folder,
        read: folder == Folder::Sent,
        starred: false,
        received_at: received_at.map(|at| at.parse().unwrap()),
        delivered_to: Vec::new(),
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
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.full_disk());
    assert_eq!(
        mail.send(
            &account(),
            file(Bytes::from_static(BUILT)),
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
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let header = id("<kiln-7@quillfeather.org>");
    let raw = Bytes::from_static(BUILT);
    mail.send(
        &account(),
        file(raw.clone()),
        placed(Folder::Sent, None),
        None,
    )
    .await
    .unwrap();
    let before = mail.find_received(&account(), &header).await.unwrap();
    let arrived = placed(Folder::Inbox, Some("2026-03-04T12:00:00Z"));
    let received = mail
        .store(&account(), &file(raw), arrived, None)
        .await
        .unwrap();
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
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let raw =
        Bytes::from_static(b"From: odile@lanternworks.net\r\nSubject: Rota\r\n\r\nHello.\r\n");
    let arrived = placed(Folder::Inbox, Some("2026-03-04T11:59:58Z"));
    let message = mail
        .store(&account(), &file(raw), arrived, None)
        .await
        .unwrap();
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

async fn joined_to_one_that_landed_first(test_store: &TestStore, as_a_draft: bool) -> bool {
    let unhindered = mail(test_store, test_store.blobs.clone());
    let rota =
        Bytes::from_static(b"From: odile@lanternworks.net\r\nSubject: Rota\r\n\r\nHello.\r\n");
    let arrived = placed(Folder::Inbox, Some("2026-03-04T11:59:58Z"));
    let landed = unhindered
        .store(&account(), &file(rota.clone()), arrived, None)
        .await
        .unwrap();
    let draft = if as_a_draft {
        let placement = placed(Folder::Drafts, None);
        let draft = unhindered
            .store(&account(), &file(rota), placement, None)
            .await;
        Some(draft.unwrap())
    } else {
        None
    };
    let landing = format!(
        "UPDATE messages SET thread_key = '<kiln-7@quillfeather.org>' WHERE id = '{landed}'"
    );
    let racing = StoredMail::new(
        test_store.interrupted(&landing),
        uploads(test_store.blobs.clone()),
        test_store.platform.clone(),
        Arc::new(Post),
    );
    let raw = Bytes::from_static(BUILT);
    let sent = racing
        .send(
            &account(),
            file(raw),
            placed(Folder::Sent, None),
            draft.as_ref(),
        )
        .await
        .unwrap()
        .id
        .unwrap();
    let landed = unhindered.get(&account(), &landed).await.unwrap();
    let sent = unhindered.get(&account(), &sent).await.unwrap();
    landed.summary.thread == sent.summary.thread
}

#[tokio::test]
async fn a_message_joins_the_thread_of_one_that_lands_while_it_is_stored() {
    let test_store = TestStore::open().await;
    assert!(joined_to_one_that_landed_first(&test_store, false).await);
}

#[tokio::test]
async fn a_sent_draft_joins_the_thread_of_one_that_lands_while_it_is_stored() {
    let test_store = TestStore::open().await;
    assert!(joined_to_one_that_landed_first(&test_store, true).await);
}

#[tokio::test]
async fn an_older_delivery_event_leaves_the_newer_status() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let raw = Bytes::from_static(BUILT);
    let sent = mail
        .send(&account(), file(raw), placed(Folder::Sent, None), None)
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
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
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
        .send(&account(), file(raw), placed(Folder::Sent, None), None)
        .await
        .unwrap()
        .id
        .unwrap();
    assert_eq!(
        (early, status_of(&mail, &sent).await),
        (vec![None, None], Some(DeliveryStatus::Delivered))
    );
}

fn answer_to_the_provider() -> Bytes {
    Bytes::from_static(
        b"From: Odile Marchetti <odile@lanternworks.net>\r\n\
To: ana.rivas@quillfeather.org\r\n\
Date: Tue, 03 Mar 2026 11:30:00 +0000\r\n\
Message-ID: <answer-4@lanternworks.net>\r\n\
In-Reply-To: <0100018e-glaze@eu-west-1.amazonses.com>\r\n\
References: <0100018e-glaze@eu-west-1.amazonses.com>\r\n\
Subject: Re: Kiln schedule\r\n\
\r\n\
Noon suits me.\r\n",
    )
}

#[tokio::test]
async fn a_sent_copy_given_its_message_id_late_joins_the_replies_that_name_it() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let sent = mail
        .send(
            &account(),
            file(Bytes::from_static(BUILT)),
            placed(Folder::Sent, None),
            None,
        )
        .await
        .unwrap()
        .id
        .unwrap();
    let arrived = placed(Folder::Inbox, Some("2026-03-04T12:00:20Z"));
    let answer = mail
        .store(&account(), &file(answer_to_the_provider()), arrived, None)
        .await
        .unwrap();
    mail.record_delivery(
        &account(),
        "send-7",
        delivery(DeliveryStatus::Delivered, "2026-03-04T12:00:09Z"),
    )
    .await
    .unwrap();
    let assigned =
        MessageIdHeader::try_from("<0100018e-glaze@eu-west-1.amazonses.com>".to_owned()).unwrap();
    for _ in 0..2 {
        mail.assign_message_id(&account(), &sent, &assigned)
            .await
            .unwrap();
    }
    let copy = mail.get(&account(), &sent).await.unwrap();
    assert_eq!(copy.message_id_header, Some(assigned));
    assert_eq!(copy.summary.thread, thread_of(&mail, &answer).await);
    assert_eq!(
        (copy.summary.folder, copy.summary.read),
        (Folder::Sent, true)
    );
    assert_eq!(
        status_of(&mail, &sent).await,
        Some(DeliveryStatus::Delivered)
    );
    let raw = mail.raw(&account(), &sent).await.unwrap();
    assert_eq!(
        collect(raw.body, None).await.unwrap(),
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
    assert_eq!(test_store.files(), 2);
}

#[tokio::test]
async fn a_conversation_leaves_out_its_trash_and_spam_except_in_those_folders() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    for (number, folder, body) in [
        (1, Folder::Inbox, "Noon works."),
        (2, Folder::Archive, "Bring tiles."),
        (3, Folder::Trash, "Forget it."),
        (4, Folder::Spam, "Win a kiln."),
    ] {
        let arrived = placed(folder, Some("2026-03-04T12:00:00Z"));
        mail.store(&account(), &file(reply(number, body)), arrived, None)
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
        (
            seen,
            mail.thread(&account(), &thread)
                .await
                .unwrap()
                .messages
                .len()
        ),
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

async fn arrive(mail: &StoredMail, number: u8) -> MessageId {
    let arrived = placed(Folder::Trash, Some("2026-03-04T12:00:00Z"));
    mail.store(
        &account(),
        &file(reply(number, "Noon works.")),
        arrived,
        None,
    )
    .await
    .unwrap()
}

async fn thread_of(mail: &StoredMail, message: &MessageId) -> ThreadId {
    mail.get(&account(), message).await.unwrap().summary.thread
}

async fn delete(mail: &StoredMail, messages: &[&MessageId]) {
    let ids: Vec<MessageId> = messages.iter().copied().cloned().collect();
    mail.delete(&account(), &MessageIds::try_from(ids).unwrap())
        .await
        .unwrap();
}

fn marker(date: &str) -> DeletedMarker {
    DeletedMarker {
        date: date.parse().unwrap(),
        deleted_at: NOW.parse().unwrap(),
    }
}

async fn stored_markers(test_store: &TestStore) -> usize {
    test_store
        .database
        .query(Statement::new(
            "SELECT thread FROM deleted_messages",
            Vec::new(),
        ))
        .await
        .unwrap()
        .len()
}

#[tokio::test]
async fn a_message_deleted_for_good_leaves_its_date_in_the_conversation() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let kept = arrive(&mail, 2).await;
    let (later, earlier) = (arrive(&mail, 3).await, arrive(&mail, 1).await);
    let thread = thread_of(&mail, &kept).await;
    delete(&mail, &[&later]).await;
    delete(&mail, &[&earlier, &later]).await;
    let opened = mail.thread(&account(), &thread).await.unwrap();
    assert_eq!(
        (
            opened
                .messages
                .into_iter()
                .map(|message| message.summary.id)
                .collect::<Vec<_>>(),
            opened.deleted
        ),
        (
            vec![kept],
            vec![
                marker("2026-03-03T11:30:00Z"),
                marker("2026-03-03T13:30:00Z")
            ]
        )
    );
}

#[tokio::test]
async fn a_conversation_with_no_message_left_keeps_no_marker() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let (first, second) = (arrive(&mail, 1).await, arrive(&mail, 2).await);
    delete(&mail, &[&first]).await;
    let before = stored_markers(&test_store).await;
    delete(&mail, &[&second]).await;
    assert_eq!((before, stored_markers(&test_store).await), (1, 0));
}

#[tokio::test]
async fn a_conversation_its_last_draft_leaves_keeps_no_marker() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let other = mail
        .store(
            &account(),
            &file(Bytes::from_static(BUILT)),
            placed(Folder::Sent, None),
            None,
        )
        .await
        .unwrap();
    let answer = Bytes::from(
        String::from_utf8(reply(1, "Noon works.").to_vec())
            .unwrap()
            .replace("<kiln-7@quillfeather.org>", "<glaze-2@lanternworks.net>"),
    );
    let draft = mail
        .store(
            &account(),
            &file(answer.clone()),
            placed(Folder::Drafts, None),
            None,
        )
        .await
        .unwrap();
    let gone = mail
        .store(
            &account(),
            &file(answer),
            placed(Folder::Trash, Some("2026-03-04T12:00:00Z")),
            None,
        )
        .await
        .unwrap();
    delete(&mail, &[&gone]).await;
    let before = stored_markers(&test_store).await;
    mail.replace(
        &account(),
        &draft,
        file(reply(2, "Noon works.")),
        placed(Folder::Drafts, None),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            before,
            stored_markers(&test_store).await,
            thread_of(&mail, &draft).await
        ),
        (1, 0, thread_of(&mail, &other).await)
    );
}

#[tokio::test]
async fn purging_an_account_removes_its_markers() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    arrive(&mail, 1).await;
    delete(&mail, &[&arrive(&mail, 2).await]).await;
    let before = stored_markers(&test_store).await;
    mail.purge(&account()).await.unwrap();
    assert_eq!((before, stored_markers(&test_store).await), (1, 0));
}

#[tokio::test]
async fn a_reply_that_was_never_sent_leaves_no_marker() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let received = arrive(&mail, 1).await;
    let thread = thread_of(&mail, &received).await;
    let draft = mail
        .store(
            &account(),
            &file(reply(2, "Never mind.")),
            placed(Folder::Drafts, None),
            None,
        )
        .await
        .unwrap();
    mail.move_to(
        &account(),
        &MessageIds::try_from(vec![draft.clone()]).unwrap(),
        Folder::Trash,
    )
    .await
    .unwrap();
    let sent = mail
        .send(
            &account(),
            file(reply(3, "Noon works.")),
            placed(Folder::Sent, None),
            None,
        )
        .await
        .unwrap()
        .id
        .unwrap();
    delete(&mail, &[&draft, &sent]).await;
    assert_eq!(
        mail.thread(&account(), &thread).await.unwrap().deleted,
        vec![marker("2026-03-03T13:30:00Z")]
    );
}

#[tokio::test]
async fn unread_messages_are_counted_in_one_folder_of_one_account() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let mut inbox = Vec::new();
    for (number, folder) in [
        (1, Folder::Inbox),
        (2, Folder::Inbox),
        (3, Folder::Inbox),
        (4, Folder::Archive),
    ] {
        let arrived = placed(folder, Some("2026-03-04T12:00:00Z"));
        let id = mail
            .store(
                &account(),
                &file(reply(number, "Noon works.")),
                arrived,
                None,
            )
            .await
            .unwrap();
        inbox.push(id);
    }
    let other = id("account-bo.tanaka");
    let arrived = placed(Folder::Inbox, Some("2026-03-04T12:00:00Z"));
    mail.store(&other, &file(reply(5, "Noon works.")), arrived, None)
        .await
        .unwrap();
    let read = MessageIds::try_from(vec![inbox[0].clone()]).unwrap();
    let flags = Flags {
        read: Some(true),
        starred: None,
    };
    mail.set_flags(&account(), &read, flags).await.unwrap();
    let mut counts = Vec::new();
    for folder in [Folder::Inbox, Folder::Archive, Folder::Spam] {
        counts.push(mail.unread(&account(), folder).await.unwrap());
    }
    assert_eq!(counts, [2, 1, 0]);
}

#[tokio::test]
async fn messages_are_looked_up_by_id_newest_first_in_one_account() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let mut stored = Vec::new();
    for (owner, number, folder) in [
        (account(), 1, Folder::Archive),
        (account(), 3, Folder::Trash),
        (account(), 2, Folder::Inbox),
        (id("account-bo.tanaka"), 4, Folder::Inbox),
    ] {
        let arrived = placed(folder, Some("2026-03-04T12:00:00Z"));
        let id = mail
            .store(&owner, &file(reply(number, "Noon works.")), arrived, None)
            .await
            .unwrap();
        stored.push(id);
    }
    let wanted = vec![
        stored[0].clone(),
        id("message-404"),
        stored[3].clone(),
        stored[1].clone(),
        stored[0].clone(),
    ];
    let found = mail
        .lookup(&account(), &MessageIds::try_from(wanted).unwrap())
        .await
        .unwrap();
    let mut read = Vec::new();
    for index in [1, 0] {
        read.push(mail.get(&account(), &stored[index]).await.unwrap().summary);
    }
    assert_eq!(found, read);
}

#[tokio::test]
async fn a_message_is_found_by_the_tag_of_the_address_it_was_sent_to() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let tagged = Bytes::from(
        String::from_utf8(reply(1, "Noon works.").to_vec())
            .unwrap()
            .replace("To: ana.rivas@", "To: ana.rivas+glaze@"),
    );
    let arrived = || placed(Folder::Inbox, Some("2026-03-04T12:00:00Z"));
    let wanted = mail
        .store(&account(), &file(tagged), arrived(), None)
        .await
        .unwrap();
    mail.store(&account(), &file(reply(2, "Bring tiles.")), arrived(), None)
        .await
        .unwrap();
    let mut found = Vec::new();
    for query in [
        "to:ana.rivas+glaze@quillfeather.org",
        "to:glaze",
        "to:ana.rivas+shop@quillfeather.org",
    ] {
        let page = mail
            .search(
                &account(),
                parse_search(query, id("Europe/Lisbon")).unwrap(),
                None,
                Limit::default(),
            )
            .await
            .unwrap();
        found.push(
            page.items
                .into_iter()
                .map(|message| (message.id, message.head.to[0].address.to_string()))
                .collect::<Vec<_>>(),
        );
    }
    let hit = vec![(wanted, "ana.rivas+glaze@quillfeather.org".to_owned())];
    assert_eq!(found, [hit.clone(), hit, vec![]]);
}

#[tokio::test]
async fn a_message_is_found_by_an_address_its_headers_never_name() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let arrived = |address: &str| Placement {
        delivered_to: vec![id(address)],
        ..placed(Folder::Inbox, Some("2026-03-04T12:00:00Z"))
    };
    let mut stored = Vec::new();
    for (number, address) in [
        (1, "ana.rivas@quillfeather.org"),
        (2, "ana.rivas+shop@quillfeather.org"),
    ] {
        let placement = arrived(address);
        stored.push(
            mail.store(
                &account(),
                &file(reply(number, "Noon works.")),
                placement,
                None,
            )
            .await
            .unwrap(),
        );
    }
    for address in [
        "ana.rivas+glaze@quillfeather.org",
        "Ana.Rivas+Glaze@quillfeather.org",
    ] {
        mail.add_delivered_to(&account(), &stored[0], &id(address))
            .await
            .unwrap();
    }
    let kept = mail.get(&account(), &stored[0]).await.unwrap().delivered_to;
    let mut found = Vec::new();
    for query in [
        "deliveredto:ana.rivas+glaze@quillfeather.org",
        "deliveredto:shop",
        "to:glaze",
        "deliveredto:kiln",
    ] {
        let query = parse_search(query, id("Europe/Lisbon")).unwrap();
        let page = mail
            .search(&account(), query, None, Limit::default())
            .await
            .unwrap();
        found.push(
            page.items
                .into_iter()
                .map(|message| message.id)
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(
        (kept, found),
        (
            vec![
                id("ana.rivas@quillfeather.org"),
                id("ana.rivas+glaze@quillfeather.org"),
            ],
            vec![
                vec![stored[0].clone()],
                vec![stored[1].clone()],
                vec![],
                vec![]
            ]
        )
    );
}

#[tokio::test]
async fn a_delivery_event_for_a_purged_account_is_dropped() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let event = delivery(DeliveryStatus::Delivered, "2026-03-04T12:00:09Z");
    let found = mail
        .record_delivery(&id("account-odile"), "send-7", event)
        .await
        .unwrap();
    assert_eq!(
        (found, test_store.rows("pending_deliveries").await),
        (None, 0)
    );
}

#[tokio::test]
async fn a_message_is_emptied_by_the_time_it_was_put_away() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let mut stored = Vec::new();
    for (number, folder) in [(1, Folder::Trash), (2, Folder::Spam), (3, Folder::Inbox)] {
        let old = placed(folder, Some("2025-01-01T12:00:00Z"));
        let raw = reply(number, "Noon works.");
        stored.push(mail.store(&account(), &file(raw), old, None).await.unwrap());
    }
    let empty = async |before: &str| {
        let before = before.parse().unwrap();
        let gone = mail.empty_trash(&account(), before).await.unwrap();
        gone.into_iter().map(|gone| gone.id).collect::<Vec<_>>()
    };
    let moved = async |message: &MessageId, folder, at: &str| {
        let ids = MessageIds::try_from(vec![message.clone()]).unwrap();
        let sql = test_store.sql.mail();
        sql.move_to(&account(), &ids, folder, at.parse().unwrap())
            .await
            .unwrap();
    };
    assert_eq!(empty(NOW).await, []);
    moved(&stored[0], Folder::Trash, "2026-03-09T12:00:00Z").await;
    moved(&stored[1], Folder::Trash, "2026-03-09T12:00:00Z").await;
    moved(&stored[2], Folder::Trash, "2026-03-08T12:00:00Z").await;
    assert_eq!(empty("2026-03-08T00:00:00Z").await, stored[..1]);
    assert_eq!(stored_markers(&test_store).await, 1);
    assert_eq!(empty("2026-03-09T00:00:00Z").await, stored[2..]);
    assert_eq!(
        (test_store.rows("messages").await, test_store.files()),
        (1, 1)
    );
}

#[tokio::test]
async fn a_message_taken_out_as_the_trash_is_emptied_is_kept_whole() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let mut stored = Vec::new();
    for number in 0..2 {
        let raw = reply(number, "Noon works.");
        let arrived = placed(Folder::Trash, Some(NOW));
        stored.push(
            mail.store(&account(), &file(raw), arrived, None)
                .await
                .unwrap(),
        );
    }
    let meddled = StoredMail::new(
        test_store.interrupted(&format!(
            "UPDATE messages SET folder = 'inbox' WHERE id = '{}'",
            stored[0]
        )),
        uploads(test_store.blobs.clone()),
        test_store.platform.clone(),
        Arc::new(Post),
    );
    let before = "2026-03-05T00:00:00Z".parse().unwrap();
    let gone = meddled.empty_trash(&account(), before).await.unwrap();
    assert_eq!(
        gone.into_iter().map(|gone| gone.id).collect::<Vec<_>>(),
        stored[1..]
    );
    assert!(mail.raw(&account(), &stored[0]).await.is_ok());
    assert_eq!(
        (stored_markers(&test_store).await, test_store.files()),
        (1, 1)
    );
}

#[tokio::test]
async fn the_space_mail_takes_follows_what_one_account_keeps() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let raw = Bytes::from_static(BUILT);
    let mut longer = BUILT.to_vec();
    longer.extend_from_slice(b"And ends at dusk.\r\n");
    let other = id("account-bo.tanaka");
    let empty = mail.used(&account()).await.unwrap();
    let draft = mail
        .store(
            &account(),
            &file(raw.clone()),
            placed(Folder::Trash, None),
            None,
        )
        .await
        .unwrap();
    mail.store(
        &other,
        &file(raw.clone()),
        placed(Folder::Inbox, None),
        None,
    )
    .await
    .unwrap();
    let stored = mail.used(&account()).await.unwrap();
    mail.replace(
        &account(),
        &draft,
        file(Bytes::from(longer)),
        placed(Folder::Trash, None),
    )
    .await
    .unwrap();
    let replaced = mail.used(&account()).await.unwrap();
    delete(&mail, &[&draft]).await;
    assert_eq!(
        (
            empty,
            stored,
            replaced,
            mail.used(&account()).await.unwrap(),
            mail.used(&other).await.unwrap(),
        ),
        (0, 202, 221, 0, 202)
    );
}

fn note(size: u64) -> NewAttachmentUpload {
    NewAttachmentUpload {
        filename: id("Forno às 9h.txt"),
        media_type: id("text/plain"),
        size,
    }
}

async fn uploaded(mail: &StoredMail) -> UploadId {
    let upload = mail.start_upload(&account(), note(5)).await.unwrap();
    mail.write_part(
        &account(),
        &upload.id,
        1,
        body(Bytes::from_static(b"glaze")),
    )
    .await
    .unwrap();
    mail.complete_upload(&account(), &upload.id).await.unwrap();
    upload.id
}

async fn kept(test_store: &TestStore) -> (i64, i64) {
    (
        test_store.rows("mail_uploads").await,
        test_store.rows("mail_upload_parts").await,
    )
}

#[tokio::test]
async fn an_uploaded_attachment_is_read_again_and_again_under_its_name_and_type() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let upload = uploaded(&mail).await;
    for _ in 0..2 {
        let found = mail.uploaded(&account(), &upload).await.unwrap();
        assert_eq!(found.filename.as_str(), "Forno às 9h.txt");
        assert_eq!(found.blob.media_type.as_str(), "text/plain");
        assert_eq!(&collect(found.blob.body, None).await.unwrap()[..], b"glaze");
    }
}

#[tokio::test]
async fn an_upload_is_attached_only_once_its_bytes_are_there() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let upload = mail.start_upload(&account(), note(5)).await.unwrap().id;
    let early = mail.complete_upload(&account(), &upload).await;
    let unfinished = mail.uploaded(&account(), &upload).await;
    assert!(matches!(early, Err(MailError::UploadIncomplete)));
    assert!(matches!(unfinished, Err(MailError::UploadIncomplete)));
}

#[tokio::test]
async fn nothing_more_is_sent_to_a_completed_upload() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let upload = uploaded(&mail).await;
    let late = mail
        .write_part(&account(), &upload, 1, body(Bytes::from_static(b"stain")))
        .await;
    mail.complete_upload(&account(), &upload).await.unwrap();
    let found = mail.uploaded(&account(), &upload).await.unwrap();
    assert!(matches!(late, Err(MailError::UploadNotFound)));
    assert_eq!(&collect(found.blob.body, None).await.unwrap()[..], b"glaze");
}

#[tokio::test]
async fn an_attachment_that_cannot_fit_in_a_message_is_refused_before_it_is_sent() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    assert!(mail.start_upload(&account(), note(5700)).await.is_ok());
    assert!(matches!(
        mail.start_upload(&account(), note(5701)).await,
        Err(MailError::AttachmentTooLarge)
    ));
}

#[tokio::test]
async fn another_accounts_upload_is_not_found() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    let upload = uploaded(&mail).await;
    let other = id("account-of-bo");
    assert!(matches!(
        mail.uploaded(&other, &upload).await,
        Err(MailError::UploadNotFound)
    ));
    assert!(matches!(
        mail.delete_upload(&other, &upload).await,
        Err(MailError::UploadNotFound)
    ));
}

#[tokio::test]
async fn uploads_unused_since_the_given_time_are_deleted_with_their_bytes() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    uploaded(&mail).await;
    mail.start_upload(&account(), note(9)).await.unwrap();
    let key = stored_key(&test_store).await;
    mail.delete_uploads_before(&account(), NOW.parse().unwrap())
        .await
        .unwrap();
    let before = kept(&test_store).await;
    let after = "2026-03-04T12:00:01Z".parse().unwrap();
    mail.delete_uploads_before(&account(), after).await.unwrap();
    assert_eq!((before, kept(&test_store).await), ((2, 1), (0, 0)));
    assert!(matches!(
        test_store.blobs.get(&key).await,
        Err(BlobError::NotFound)
    ));
}

#[tokio::test]
async fn erasing_an_accounts_mail_erases_its_uploads() {
    let test_store = TestStore::open().await;
    let mail = mail(&test_store, test_store.blobs.clone());
    uploaded(&mail).await;
    let key = stored_key(&test_store).await;
    mail.purge(&account()).await.unwrap();
    assert_eq!(kept(&test_store).await, (0, 0));
    assert!(matches!(
        test_store.blobs.get(&key).await,
        Err(BlobError::NotFound)
    ));
}

async fn stored_key(test_store: &TestStore) -> BlobKey {
    let rows = test_store
        .database
        .query(Statement::new(
            "SELECT blob_key FROM mail_uploads WHERE completed = 1",
            Vec::new(),
        ))
        .await
        .unwrap();
    BlobKey::try_from(rows[0].text(0).unwrap()).unwrap()
}
