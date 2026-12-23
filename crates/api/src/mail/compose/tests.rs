use metis_gateway_contract::mail::parse_mail;

use super::*;
use crate::fakes::{at, id};

fn mailbox(address: &str, name: Option<&str>) -> Mailbox {
    Mailbox {
        address: id(address),
        name: name.map(id),
    }
}

fn outgoing() -> Outgoing {
    Outgoing {
        from: mailbox("ana.rivas@quillfeather.org", Some("Ana Rivas")),
        to: vec![mailbox("tomas@lanternworks.net", Some("Tomás Brandvold"))],
        cc: vec![mailbox("ines@lanternworks.net", None)],
        bcc: vec![mailbox("odile@kilnhouse.example", None)],
        reply_to: vec![mailbox("studio@quillfeather.org", None)],
        subject: id("Glaze test results"),
        html: Some("<p>The <b>celadon</b> held.</p>".to_owned()),
        text: Some("The celadon held.".to_owned()),
        in_reply_to: Some(id("<kiln-7@lanternworks.net>")),
        references: vec![
            id("<kiln-1@lanternworks.net>"),
            id("<kiln-7@lanternworks.net>"),
        ],
        attachments: vec![Attachment {
            filename: id("firing-log.csv"),
            media_type: id("text/csv"),
            bytes: Bytes::from_static(b"cone,minutes\n6,540\n"),
        }],
        invitation: None,
        message_id: id("<019cb-draft@quillfeather.org>"),
        date: at("2026-03-04T12:00:00Z"),
    }
}

#[test]
fn a_composed_message_reads_back_with_every_field() {
    let parsed = parse_mail(&compose(&outgoing()).unwrap()).unwrap();
    let attachment = parsed.attachments.first().unwrap();
    assert_eq!(
        (
            parsed.head.from,
            parsed.head.to,
            parsed.body.cc,
            parsed.body.bcc,
            parsed.body.reply_to,
            parsed.head.subject.as_str().to_owned(),
            parsed.body.in_reply_to,
            parsed.body.references,
            parsed.message_id_header,
            parsed.date,
            (
                attachment
                    .filename
                    .as_ref()
                    .map(|name| name.as_str().to_owned()),
                attachment.media_type.as_str().to_owned(),
                attachment.bytes.clone(),
            ),
        ),
        (
            mailbox("ana.rivas@quillfeather.org", Some("Ana Rivas")),
            vec![mailbox("tomas@lanternworks.net", Some("Tomás Brandvold"))],
            vec![mailbox("ines@lanternworks.net", None)],
            vec![mailbox("odile@kilnhouse.example", None)],
            vec![mailbox("studio@quillfeather.org", None)],
            "Glaze test results".to_owned(),
            Some(id("<kiln-7@lanternworks.net>")),
            vec![
                id("<kiln-1@lanternworks.net>"),
                id("<kiln-7@lanternworks.net>")
            ],
            Some(id("<019cb-draft@quillfeather.org>")),
            Some(at("2026-03-04T12:00:00Z")),
            (
                Some("firing-log.csv".to_owned()),
                "text/csv".to_owned(),
                Bytes::from_static(b"cone,minutes\n6,540\n"),
            ),
        )
    );
}

#[test]
fn a_message_without_recipients_still_composes() {
    let mut draft = outgoing();
    draft.to.clear();
    draft.cc.clear();
    draft.bcc.clear();
    let parsed = parse_mail(&compose(&draft).unwrap()).unwrap();
    assert_eq!(parsed.head.to, Vec::new());
}

#[test]
fn an_invitation_stands_beside_the_text_and_is_named() {
    let raw = compose(&Outgoing {
        attachments: Vec::new(),
        invitation: Some(Invitation {
            method: "CANCEL",
            file: "BEGIN:VCALENDAR\r\nSUMMARY:Tomás\r\nEND:VCALENDAR\r\n".to_owned(),
        }),
        ..outgoing()
    })
    .unwrap();
    let parsed = parse_mail(&raw).unwrap();
    let file = parsed.attachments.first().unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("multipart/alternative"));
    assert_eq!(
        (
            parsed.body.text.as_deref(),
            file.filename.as_ref().map(HeaderText::as_str),
            file.sent_type(),
            file.bytes.clone(),
        ),
        (
            Some("The celadon held."),
            Some("invite.ics"),
            "text/calendar; charset=utf-8; method=CANCEL".to_owned(),
            Bytes::from("BEGIN:VCALENDAR\r\nSUMMARY:Tomás\r\nEND:VCALENDAR\r\n"),
        )
    );
}
