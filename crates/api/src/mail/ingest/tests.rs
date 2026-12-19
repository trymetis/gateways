use futures_executor::block_on;
use metis_gateway_contract::mail::Folder;

use super::*;
use crate::fakes::{gateway, id};

const RAW: &[u8] = b"From: Odile Marchetti <odile@lanternworks.net>\r\n\
To: ana.rivas@quillfeather.org\r\n\
Subject: Kiln schedule\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@lanternworks.net>\r\n\
\r\n\
Firing starts at noon.\r\n";

fn incoming(recipients: &[&str], verdict: Verdict) -> Incoming {
    Incoming {
        raw: Bytes::from_static(RAW),
        recipients: recipients.iter().map(|address| id(address)).collect(),
        verdict,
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
        },
    ))
    .unwrap();
    assert_eq!(
        (report.unparsed, fakes.changes.all().len()),
        (vec![(ana, None)], 0)
    );
}
