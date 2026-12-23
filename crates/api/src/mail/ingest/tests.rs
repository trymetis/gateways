use futures_executor::block_on;
use metis_gateway_contract::mail::Folder;
use metis_gateway_contract::page::Limit;

use super::*;
use crate::fakes::{gateway, id};

const RAW: &[u8] = b"From: Odile Marchetti <odile@lanternworks.net>\r\n\
To: ana.rivas@quillfeather.org\r\n\
Subject: Kiln schedule\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@lanternworks.net>\r\n\
\r\n\
Firing starts at noon.\r\n";

const RAW_WITHOUT_MESSAGE_ID: &[u8] = b"From: Odile Marchetti <odile@lanternworks.net>\r\n\
To: ana.rivas@quillfeather.org\r\n\
Subject: Glaze order\r\n\
Date: Wed, 04 Mar 2026 11:15:00 +0000\r\n\
\r\n\
Twelve jars of celadon.\r\n";

const PROVIDER_ID: &str = "0100018e-ses-glaze-4417";

fn incoming(recipients: &[&str], verdict: Verdict) -> Incoming {
    Incoming {
        raw: Bytes::from_static(RAW),
        recipients: recipients.iter().map(|address| id(address)).collect(),
        verdict,
        provider_id: None,
    }
}

fn from_provider(raw: &'static [u8]) -> Incoming {
    Incoming {
        raw: Bytes::from_static(raw),
        recipients: vec![id("ana.rivas@quillfeather.org")],
        verdict: Verdict::Clean,
        provider_id: Some(PROVIDER_ID.to_owned()),
    }
}

#[test]
fn mail_is_stored_only_for_accounts_on_the_domain() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let report = block_on(ingest(
        &gateway,
        incoming(
            &[
                "ana.rivas@quillfeather.org",
                "nobody@quillfeather.org",
                "ana.rivas@elsewhere.example",
            ],
            Verdict::Clean,
        ),
    ))
    .unwrap();
    assert_eq!(
        (
            report
                .stored
                .iter()
                .map(|(account, _)| account.clone())
                .collect::<Vec<_>>(),
            report.dropped,
            fakes.mail.folder_of(&report.stored.first().unwrap().1),
        ),
        (
            vec![ana],
            vec![
                id("nobody@quillfeather.org"),
                id("ana.rivas@elsewhere.example")
            ],
            Some(Folder::Inbox),
        )
    );
}

#[test]
fn the_same_message_arriving_twice_is_stored_once() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    block_on(ingest(
        &gateway,
        incoming(&["ana.rivas@quillfeather.org"], Verdict::Clean),
    ))
    .unwrap();
    let again = block_on(ingest(
        &gateway,
        incoming(&["ana.rivas@quillfeather.org"], Verdict::Clean),
    ))
    .unwrap();
    assert_eq!((again.duplicates, fakes.mail.count(&ana)), (vec![ana], 1));
}

#[test]
fn mail_for_a_deleted_account_is_dropped() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    fakes.accounts.mark_deleted(&ana);
    let report = block_on(ingest(
        &gateway,
        incoming(&["ana.rivas@quillfeather.org"], Verdict::Clean),
    ))
    .unwrap();
    assert_eq!(report.dropped, vec![id("ana.rivas@quillfeather.org")]);
}

#[test]
fn a_spam_verdict_files_the_message_in_spam() {
    let (gateway, fakes) = gateway();
    fakes.accounts.add("ana.rivas", None, None);
    let report = block_on(ingest(
        &gateway,
        incoming(&["Ana.Rivas@QuillFeather.org"], Verdict::Spam),
    ))
    .unwrap();
    assert_eq!(
        fakes.mail.folder_of(&report.stored.first().unwrap().1),
        Some(Folder::Spam)
    );
}

#[test]
fn a_message_that_does_not_parse_is_reported_and_not_announced() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let report = block_on(ingest(
        &gateway,
        Incoming {
            raw: Bytes::from_static(b"no headers at all"),
            recipients: vec![id("ana.rivas@quillfeather.org")],
            verdict: Verdict::Clean,
            provider_id: None,
        },
    ))
    .unwrap();
    assert_eq!(
        (report.unparsed, fakes.changes.all().len()),
        (vec![(ana, None)], 0)
    );
}

#[test]
fn a_message_without_a_message_id_redelivered_under_its_provider_id_is_stored_once() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    block_on(ingest(&gateway, from_provider(RAW_WITHOUT_MESSAGE_ID))).unwrap();
    let again = block_on(ingest(&gateway, from_provider(RAW_WITHOUT_MESSAGE_ID))).unwrap();
    assert_eq!((again.duplicates, fakes.mail.count(&ana)), (vec![ana], 1));
}

#[test]
fn a_provider_id_no_claimed_account_holds_is_unstored() {
    let (gateway, fakes) = gateway();
    fakes.accounts.add("ana.rivas", None, None);
    assert!(
        block_on(unstored(
            &gateway,
            &[id("ana.rivas@quillfeather.org")],
            PROVIDER_ID
        ))
        .unwrap()
    );
}

#[test]
fn a_provider_id_every_claimed_account_holds_is_not_unstored() {
    let (gateway, fakes) = gateway();
    fakes.accounts.add("ana.rivas", None, None);
    block_on(ingest(&gateway, from_provider(RAW))).unwrap();
    assert!(
        !block_on(unstored(
            &gateway,
            &[
                id("ana.rivas@quillfeather.org"),
                id("nobody@quillfeather.org")
            ],
            PROVIDER_ID
        ))
        .unwrap()
    );
}

#[test]
fn mail_for_no_known_account_is_not_unstored() {
    let (gateway, _) = gateway();
    assert!(
        !block_on(unstored(
            &gateway,
            &[id("nobody@quillfeather.org")],
            PROVIDER_ID
        ))
        .unwrap()
    );
}

#[test]
fn mail_to_oneself_arrives_beside_its_sent_copy() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let mail = incoming(&["ana.rivas@quillfeather.org"], Verdict::Clean);
    let sent = fakes.mail.put(&ana, &mail.raw, Folder::Sent);
    let report = block_on(ingest(&gateway, mail)).unwrap();
    assert_eq!(
        (
            fakes.mail.folder_of(&sent),
            fakes.mail.folder_of(&report.stored.first().unwrap().1),
            fakes.mail.count(&ana)
        ),
        (Some(Folder::Sent), Some(Folder::Inbox), 2)
    );
}

#[test]
fn mail_to_an_address_with_a_tag_reaches_the_account_before_the_plus() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let report = block_on(ingest(
        &gateway,
        incoming(&["Ana.Rivas+kiln+2026@quillfeather.org"], Verdict::Clean),
    ))
    .unwrap();
    let stored: Vec<AccountId> = report
        .stored
        .into_iter()
        .map(|(account, _)| account)
        .collect();
    assert_eq!((stored, report.dropped), (vec![ana], vec![]));
}

#[test]
fn mail_to_an_account_and_to_its_tagged_address_is_stored_once() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let both = [
        "ana.rivas+kiln@quillfeather.org",
        "ana.rivas@quillfeather.org",
    ];
    block_on(ingest(&gateway, incoming(&both, Verdict::Clean))).unwrap();
    assert_eq!(fakes.mail.count(&ana), 1);
}

#[test]
fn a_tag_with_no_account_before_it_is_dropped() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let wrong = [
        "+ana.rivas@quillfeather.org",
        "kiln+ana.rivas@quillfeather.org",
    ];
    let report = block_on(ingest(&gateway, incoming(&wrong, Verdict::Clean))).unwrap();
    assert_eq!((report.dropped.len(), fakes.mail.count(&ana)), (2, 0));
}

fn delivered_to(fakes: &crate::fakes::Fakes, account: &AccountId) -> Vec<Vec<String>> {
    let page = block_on(
        fakes
            .mail
            .list(account, Folder::Inbox, None, Limit::default()),
    )
    .unwrap();
    page.items
        .into_iter()
        .map(|summary| {
            let message = block_on(fakes.mail.get(account, &summary.id)).unwrap();
            message
                .delivered_to
                .iter()
                .map(ToString::to_string)
                .collect()
        })
        .collect()
}

#[test]
fn a_message_keeps_every_address_it_was_delivered_to() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    let recipients = [
        "ana.rivas+glaze@quillfeather.org",
        "ana.rivas@quillfeather.org",
        "Ana.Rivas@quillfeather.org",
    ];
    block_on(ingest(&gateway, incoming(&recipients, Verdict::Clean))).unwrap();
    assert_eq!(
        delivered_to(&fakes, &ana),
        [[
            "ana.rivas+glaze@quillfeather.org",
            "ana.rivas@quillfeather.org"
        ]]
    );
}

#[test]
fn a_message_delivered_again_to_another_address_gains_it() {
    let (gateway, fakes) = gateway();
    let ana = fakes.accounts.add("ana.rivas", None, None);
    for recipient in [
        "ana.rivas@quillfeather.org",
        "ana.rivas+glaze@quillfeather.org",
        "ana.rivas+glaze@quillfeather.org",
    ] {
        block_on(ingest(&gateway, incoming(&[recipient], Verdict::Clean))).unwrap();
    }
    assert_eq!(
        delivered_to(&fakes, &ana),
        [[
            "ana.rivas@quillfeather.org",
            "ana.rivas+glaze@quillfeather.org"
        ]]
    );
}
