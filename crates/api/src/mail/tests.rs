use std::sync::Arc;

use axum::body::Body;
use axum::http::Request;
use metis_gateway_contract::change::{Change, ItemChange, LocatedKind};
use metis_gateway_contract::mail::{Folder, parse_mail};
use serde_json::{Value, json};

use crate::fakes::{
    ACCOUNT_TOKEN, Answer, Fakes, at, call, gateway, id, json_request, signed_in_account,
};
use crate::gateway::Gateway;

const ARRIVED: &[u8] = b"From: Odile Marchetti <odile@lanternworks.net>\r\n\
To: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
Subject: Kiln schedule\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@lanternworks.net>\r\n\
List-Id: Kiln crew <kiln.lanternworks.net>\r\n\
List-Id: Second list <other.lanternworks.net>\r\n\
\r\n\
Firing starts at noon.\r\n";

fn setup() -> (
    std::sync::Arc<crate::gateway::Gateway>,
    Fakes,
    metis_gateway_contract::id::AccountId,
) {
    let (gateway, fakes) = gateway();
    let (account, _) = signed_in_account(&fakes);
    (gateway, fakes, account)
}

#[test]
fn deleting_outside_trash_moves_to_trash_and_records_where_it_was() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Archive);
    let answer = call(
        &gateway,
        json_request(
            "DELETE",
            &format!("/v2/mail/messages/{message}"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        (
            answer.status.as_u16(),
            fakes.mail.folder_of(&message),
            fakes.changes.all()
        ),
        (
            204,
            Some(Folder::Trash),
            vec![Change::Mail(ItemChange {
                id: message,
                kind: LocatedKind::Updated {
                    location: Folder::Trash,
                    previous: Folder::Archive
                },
                at: at("2026-03-04T12:00:00Z"),
            })]
        )
    );
}

#[test]
fn deleting_from_trash_deletes_for_good() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Trash);
    call(
        &gateway,
        json_request(
            "DELETE",
            &format!("/v2/mail/messages/{message}"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        (fakes.mail.folder_of(&message), fakes.changes.all()),
        (
            None,
            vec![Change::Mail(ItemChange {
                id: message,
                kind: LocatedKind::Deleted(Folder::Trash),
                at: at("2026-03-04T12:00:00Z"),
            })]
        )
    );
}

#[test]
fn restoring_returns_a_message_to_the_folder_it_left() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Archive);
    call(
        &gateway,
        json_request(
            "DELETE",
            &format!("/v2/mail/messages/{message}"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    let answer = call(
        &gateway,
        json_request(
            "POST",
            &format!("/v2/mail/messages/{message}/restore"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        (answer.json(), fakes.mail.folder_of(&message)),
        (json!({"folder": "archive"}), Some(Folder::Archive))
    );
}

#[test]
fn restoring_with_no_known_move_returns_to_the_inbox() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Trash);
    let answer = call(
        &gateway,
        json_request(
            "POST",
            &format!("/v2/mail/messages/{message}/restore"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.json(), json!({"folder": "inbox"}));
}

#[test]
fn named_headers_answer_the_first_value_by_lowercase_name() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let answer = call(
        &gateway,
        json_request(
            "GET",
            &format!("/v2/mail/messages/{message}/headers?name=List-Id&name=Subject&name=X-Absent"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(
        answer.json(),
        json!({"headers": {"list-id": "Kiln crew <kiln.lanternworks.net>", "subject": "Kiln schedule"}})
    );
}

fn draft() -> serde_json::Value {
    json!({
        "to": [{"address": "tomas@lanternworks.net", "name": "Tomás Brandvold"}],
        "bcc": [{"address": "odile@kilnhouse.example"}],
        "subject": "Glaze test results",
        "text": "The celadon held.",
        "attachments": [{"filename": "log.csv", "mediaType": "text/csv", "contentBase64": "Y29uZSw2Cg=="}],
    })
}

#[test]
fn sending_a_draft_keeps_its_id_and_moves_it_to_sent() {
    let (gateway, fakes, _) = setup();
    let saved = call(
        &gateway,
        json_request(
            "POST",
            "/v2/mail/drafts",
            Some(ACCOUNT_TOKEN),
            Some(&draft()),
        ),
    )
    .json();
    let draft_id = saved["id"].as_str().unwrap().to_owned();
    let sent = call(
        &gateway,
        json_request(
            "POST",
            &format!("/v2/mail/drafts/{draft_id}/send"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    )
    .json();
    let raw = String::from_utf8(fakes.mail.sent().pop().unwrap().to_vec()).unwrap();
    assert_eq!(
        (
            sent["id"].clone(),
            fakes.mail.folder_of(&id(&draft_id)),
            raw.contains("From: \"Ana Rivas\" <ana.rivas@quillfeather.org>"),
            raw.contains("Bcc: <odile@kilnhouse.example>"),
            raw.contains("log.csv"),
        ),
        (json!(draft_id), Some(Folder::Sent), true, true, true)
    );
}

#[test]
fn deleting_a_draft_moves_it_to_trash() {
    let (gateway, fakes, _) = setup();
    let saved = call(
        &gateway,
        json_request(
            "POST",
            "/v2/mail/drafts",
            Some(ACCOUNT_TOKEN),
            Some(&draft()),
        ),
    )
    .json();
    let draft_id = saved["id"].as_str().unwrap().to_owned();
    call(
        &gateway,
        json_request(
            "DELETE",
            &format!("/v2/mail/drafts/{draft_id}"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(fakes.mail.folder_of(&id(&draft_id)), Some(Folder::Trash));
}

#[test]
fn a_message_outside_drafts_cannot_be_sent_as_a_draft() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let answer = call(
        &gateway,
        json_request(
            "POST",
            &format!("/v2/mail/drafts/{message}/send"),
            Some(ACCOUNT_TOKEN),
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 404);
}

#[test]
fn forwarding_by_reference_copies_the_stored_attachment() {
    let (gateway, fakes, _) = setup();
    let saved = call(
        &gateway,
        json_request(
            "POST",
            "/v2/mail/drafts",
            Some(ACCOUNT_TOKEN),
            Some(&draft()),
        ),
    )
    .json();
    let original = saved["id"].as_str().unwrap();
    let forward = json!({
        "to": [{"address": "ines@lanternworks.net"}],
        "subject": "Fwd: Glaze test results",
        "attachments": [{"message": original, "attachment": "part-0"}],
    });
    call(
        &gateway,
        json_request("POST", "/v2/mail/send", Some(ACCOUNT_TOKEN), Some(&forward)),
    );
    let sent = metis_gateway_contract::mail::parse_mail(&fakes.mail.sent().pop().unwrap()).unwrap();
    let attachment = sent.attachments.first().unwrap();
    assert_eq!(
        (
            attachment
                .filename
                .as_ref()
                .map(|name| name.as_str().to_owned()),
            attachment.bytes.clone(),
        ),
        (
            Some("log.csv".to_owned()),
            bytes::Bytes::from_static(b"cone,6\n")
        )
    );
}

fn with_files(files: &[(&str, &str)]) -> Value {
    let attachments: Vec<Value> = files
        .iter()
        .map(|(name, content)| {
            json!({ "filename": name, "mediaType": "text/csv", "contentBase64": content })
        })
        .collect();
    json!({
        "to": [{"address": "ines@lanternworks.net"}],
        "subject": "Glaze test results",
        "attachments": attachments,
    })
}

fn files_sent(fakes: &Fakes) -> Vec<(String, Vec<u8>)> {
    let sent = parse_mail(&fakes.mail.sent().pop().unwrap()).unwrap();
    sent.attachments
        .iter()
        .map(|file| {
            let name = file.filename.as_ref().unwrap().as_str().to_owned();
            (name, file.bytes.to_vec())
        })
        .collect()
}

fn named(files: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    files
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

#[test]
fn a_draft_is_read_once_however_many_files_it_holds() {
    let (gateway, fakes, _) = setup();
    let draft = with_files(&[
        ("cones.csv", "Y29uZSw2"),
        ("glazes.csv", "Y2VsYWRvbg=="),
        ("cones.csv", "Y29uZSwxMA=="),
    ]);
    let saved = answer(&gateway, "POST", "/v2/mail/drafts", Some(&draft)).json();
    let path = format!("/v2/mail/drafts/{}/send", saved["id"].as_str().unwrap());
    answer(&gateway, "POST", &path, None);
    assert_eq!(
        files_sent(&fakes),
        named(&[
            ("cones.csv", b"cone,6"),
            ("glazes.csv", b"celadon"),
            ("cones.csv", b"cone,10"),
        ])
    );
    assert_eq!(fakes.mail.reads(), 1);
}

#[test]
fn each_message_forwarded_from_is_read_once_and_the_files_keep_their_order() {
    let (gateway, fakes, _) = setup();
    let saved = [
        with_files(&[
            ("cones.csv", "Y29uZSw2"),
            ("glazes.csv", "Y2VsYWRvbg=="),
            ("tiles.csv", "dGlsZSw0"),
        ]),
        with_files(&[("rota.csv", "bm9vbg==")]),
    ]
    .map(|draft| answer(&gateway, "POST", "/v2/mail/drafts", Some(&draft)).json());
    let [first, second] = saved.each_ref().map(|saved| saved["id"].as_str().unwrap());
    let forward = json!({
        "to": [{"address": "ines@lanternworks.net"}],
        "subject": "Fwd: Glaze test results",
        "attachments": [
            {"message": first, "attachment": "part-2"},
            {"message": second, "attachment": "part-0"},
            {"filename": "new.csv", "mediaType": "text/csv", "contentBase64": "bmV3"},
            {"message": first, "attachment": "part-0"},
        ],
    });
    answer(&gateway, "POST", "/v2/mail/send", Some(&forward));
    assert_eq!(
        files_sent(&fakes),
        named(&[
            ("tiles.csv", b"tile,4"),
            ("rota.csv", b"noon"),
            ("new.csv", b"new"),
            ("cones.csv", b"cone,6"),
        ])
    );
    assert_eq!(fakes.mail.reads(), 2);
}

#[test]
fn a_refused_message_answers_422_with_the_providers_reason() {
    let (gateway, fakes, _) = setup();
    fakes
        .mail
        .refuse_sending("the recipient domain refuses mail");
    let answer = call(
        &gateway,
        json_request("POST", "/v2/mail/send", Some(ACCOUNT_TOKEN), Some(&draft())),
    );
    assert_eq!(
        (answer.status.as_u16(), answer.json()),
        (
            422,
            json!({
                "error": "The mail provider refused the message: the recipient domain refuses mail.",
                "code": "refused",
            })
        )
    );
}

#[test]
fn a_subject_with_a_line_break_is_refused() {
    let (gateway, _, _) = setup();
    let mut bad = draft();
    bad["subject"] = json!("Glaze\r\nBcc: everyone@lanternworks.net");
    let answer = call(
        &gateway,
        json_request("POST", "/v2/mail/send", Some(ACCOUNT_TOKEN), Some(&bad)),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_search_with_an_unknown_zone_is_refused() {
    let (gateway, _, _) = setup();
    let answer = call(
        &gateway,
        json_request(
            "POST",
            "/v2/mail/search",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"query": "kiln", "timeZone": "Europe/Nowhere"})),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_search_with_an_unknown_tag_is_refused() {
    let (gateway, _, _) = setup();
    let answer = call(
        &gateway,
        json_request(
            "POST",
            "/v2/mail/search",
            Some(ACCOUNT_TOKEN),
            Some(&json!({"query": "colour:blue", "timeZone": "Europe/Lisbon"})),
        ),
    );
    assert_eq!(answer.status.as_u16(), 400);
}

#[test]
fn a_token_without_the_mail_scope_is_refused() {
    let (gateway, fakes) = gateway();
    let account = fakes.accounts.add("ines", None, None);
    let client = crate::fakes::client(&fakes, false);
    fakes
        .oauth
        .issue_access(&client, &account, "drive", "mga_drive-only");
    let answer = call(
        &gateway,
        json_request(
            "GET",
            "/v2/mail/messages?folder=inbox",
            Some("mga_drive-only"),
            None,
        ),
    );
    assert_eq!(answer.status.as_u16(), 403);
}

fn answer(
    gateway: &std::sync::Arc<crate::gateway::Gateway>,
    method: &str,
    uri: &str,
    body: Option<&serde_json::Value>,
) -> crate::fakes::Answer {
    call(
        gateway,
        json_request(method, uri, Some(ACCOUNT_TOKEN), body),
    )
}

#[test]
fn restoring_ignores_changes_made_in_trash() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Archive);
    let path = format!("/v2/mail/messages/{message}");
    answer(&gateway, "DELETE", &path, None);
    answer(&gateway, "PATCH", &path, Some(&json!({"read": true})));
    let restored = answer(&gateway, "POST", &format!("{path}/restore"), None);
    assert_eq!(restored.json(), json!({"folder": "archive"}));
}

#[test]
fn a_message_that_does_not_exist_answers_404() {
    let (gateway, _, _) = setup();
    let path = "/v2/mail/messages/message-404";
    let flags = json!({"read": true});
    assert_eq!(
        [
            answer(&gateway, "PATCH", path, Some(&flags))
                .status
                .as_u16(),
            answer(&gateway, "DELETE", path, None).status.as_u16(),
            answer(&gateway, "POST", &format!("{path}/restore"), None)
                .status
                .as_u16(),
        ],
        [404, 404, 404]
    );
}

#[test]
fn a_change_to_many_messages_names_the_ones_that_do_not_exist() {
    let (gateway, fakes, account) = setup();
    let message = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let ids = json!([message.as_str(), "message-404"]);
    let archived = answer(
        &gateway,
        "POST",
        "/v2/mail/messages/batch",
        Some(&json!({"ids": ids, "update": {"folder": "archive"}})),
    );
    let folder = fakes.mail.folder_of(&message);
    let deleted = answer(
        &gateway,
        "POST",
        "/v2/mail/messages/delete",
        Some(&json!({"ids": ids})),
    );
    assert_eq!(
        (
            archived.json(),
            folder,
            deleted.json(),
            fakes.mail.folder_of(&message)
        ),
        (
            json!({"missing": ["message-404"]}),
            Some(Folder::Archive),
            json!({"missing": ["message-404"]}),
            Some(Folder::Trash)
        )
    );
}

#[test]
fn a_message_to_nobody_is_not_sent() {
    let (gateway, fakes, _) = setup();
    let nobody = json!({"subject": "Kiln schedule", "text": "Noon."});
    let sent = answer(&gateway, "POST", "/v2/mail/send", Some(&nobody));
    let draft = answer(&gateway, "POST", "/v2/mail/drafts", Some(&nobody)).json();
    let path = format!("/v2/mail/drafts/{}/send", draft["id"].as_str().unwrap());
    let drafted = answer(&gateway, "POST", &path, None);
    assert_eq!(
        (
            sent.status.as_u16(),
            drafted.status.as_u16(),
            fakes.mail.sent().len()
        ),
        (400, 400, 0)
    );
}

#[test]
fn a_conversation_marks_a_message_deleted_for_good_without_its_text() {
    let (gateway, fakes, account) = setup();
    let kept = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let gone = fakes.mail.put(&account, ARRIVED, Folder::Trash);
    let message = answer(&gateway, "GET", &format!("/v2/mail/messages/{kept}"), None).json();
    let thread =
        url::form_urlencoded::byte_serialize(message["thread"].as_str().unwrap().as_bytes())
            .collect::<String>();
    let path = format!("/v2/mail/threads/{thread}");
    let before = answer(&gateway, "GET", &path, None).json();
    answer(
        &gateway,
        "DELETE",
        &format!("/v2/mail/messages/{gone}"),
        None,
    );
    let after = answer(&gateway, "GET", &path, None).json();
    assert_eq!(
        (before["deleted"].clone(), after["deleted"].clone()),
        (
            json!([]),
            json!([{ "date": message["date"], "deletedAt": "2026-03-04T12:00:00Z" }])
        )
    );
}

#[test]
fn unread_messages_are_counted_per_folder() {
    let (gateway, fakes, account) = setup();
    let read = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    fakes.mail.put(&account, ARRIVED, Folder::Spam);
    answer(
        &gateway,
        "PATCH",
        &format!("/v2/mail/messages/{read}"),
        Some(&json!({"read": true})),
    );
    let counts = ["inbox", "spam", "archive"].map(|folder| {
        answer(
            &gateway,
            "GET",
            &format!("/v2/mail/unread?folder={folder}"),
            None,
        )
        .json()
    });
    assert_eq!(
        counts,
        [
            json!({"unread": 2}),
            json!({"unread": 1}),
            json!({"unread": 0})
        ]
    );
}

#[test]
fn an_unread_count_needs_a_folder() {
    let (gateway, _, _) = setup();
    let status = |path| answer(&gateway, "GET", path, None).status.as_u16();
    assert_eq!(
        (
            status("/v2/mail/unread"),
            status("/v2/mail/unread?folder=kiln")
        ),
        (400, 400)
    );
}

#[test]
fn a_lookup_answers_the_rows_the_folder_lists_show() {
    let (gateway, fakes, account) = setup();
    let kept = fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let filed = fakes.mail.put(&account, ARRIVED, Folder::Archive);
    fakes.mail.put(&account, ARRIVED, Folder::Inbox);
    let found = answer(
        &gateway,
        "POST",
        "/v2/mail/messages/lookup",
        Some(&json!({"ids": [kept.as_str(), "message-404", filed.as_str()]})),
    )
    .json();
    let listed = |folder| {
        answer(
            &gateway,
            "GET",
            &format!("/v2/mail/messages?folder={folder}"),
            None,
        )
        .json()["items"][0]
            .clone()
    };
    assert_eq!(
        found,
        json!({"items": [listed("inbox"), listed("archive")], "next": null})
    );
}

#[test]
fn a_lookup_of_no_ids_or_too_many_is_refused() {
    let (gateway, _, _) = setup();
    let many: Vec<String> = (0..=1000).map(|n| format!("message-{n}")).collect();
    let statuses = [json!({"ids": []}), json!({"ids": many})].map(|body| {
        answer(&gateway, "POST", "/v2/mail/messages/lookup", Some(&body))
            .status
            .as_u16()
    });
    assert_eq!(statuses, [400, 400]);
}

fn uploading(gateway: &Arc<Gateway>, size: u64) -> Answer {
    let declared = json!({
        "filename": "Forno às 9h.txt",
        "mediaType": "text/plain",
        "size": size,
    });
    call(
        gateway,
        json_request(
            "POST",
            "/v2/mail/uploads",
            Some(ACCOUNT_TOKEN),
            Some(&declared),
        ),
    )
}

fn upload_request(method: &str, path: &str, bytes: &'static [u8]) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(format!("/v2/mail/uploads/{path}"))
        .header("authorization", format!("Bearer {ACCOUNT_TOKEN}"))
        .body(Body::from(bytes))
        .unwrap()
}

fn with_upload(upload: &str) -> Value {
    let mut draft = draft();
    draft["attachments"] = json!([{ "upload": upload }]);
    draft
}

#[test]
fn an_uploaded_file_goes_out_with_every_message_that_names_it() {
    let (gateway, fakes, _) = setup();
    let started = uploading(&gateway, 5);
    let upload = started.json()["id"].as_str().unwrap().to_owned();
    let sent = call(
        &gateway,
        upload_request("PUT", &format!("{upload}/parts/1"), b"glaze"),
    );
    let completed = call(
        &gateway,
        upload_request("POST", &format!("{upload}/complete"), b""),
    );
    let message = with_upload(&upload);
    for path in ["/v2/mail/drafts", "/v2/mail/send"] {
        let answer = call(
            &gateway,
            json_request("POST", path, Some(ACCOUNT_TOKEN), Some(&message)),
        );
        assert!(answer.status.is_success(), "{path}");
    }
    let raw = parse_mail(fakes.mail.sent().last().unwrap()).unwrap();
    assert_eq!(
        [started.status, sent.status, completed.status].map(|status| status.as_u16()),
        [201, 204, 204]
    );
    assert_eq!(
        (
            raw.attachments[0].filename.as_ref().unwrap().as_str(),
            raw.attachments[0].media_type.as_str(),
            &raw.attachments[0].bytes[..],
        ),
        ("Forno às 9h.txt", "text/plain", &b"glaze"[..])
    );
}

#[test]
fn a_message_naming_an_upload_without_its_bytes_is_not_sent() {
    let (gateway, fakes, _) = setup();
    let upload = uploading(&gateway, 5).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let send = |upload: &str| {
        let message = with_upload(upload);
        call(
            &gateway,
            json_request("POST", "/v2/mail/send", Some(ACCOUNT_TOKEN), Some(&message)),
        )
        .status
        .as_u16()
    };
    assert_eq!((send(&upload), send("upload-nobody-started")), (409, 404));
    assert_eq!(fakes.mail.sent().len(), 0);
}

#[test]
fn a_file_too_large_to_be_mailed_answers_413_before_its_bytes_are_sent() {
    let (gateway, _, _) = setup();
    assert_eq!(
        (
            uploading(&gateway, 4096).status.as_u16(),
            uploading(&gateway, 4097).status.as_u16()
        ),
        (201, 413)
    );
}

#[test]
fn a_deleted_upload_is_gone() {
    let (gateway, _, _) = setup();
    let upload = uploading(&gateway, 5).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let delete = || {
        call(&gateway, upload_request("DELETE", &upload, b""))
            .status
            .as_u16()
    };
    assert_eq!((delete(), delete()), (204, 404));
}
