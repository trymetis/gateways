use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, eventually, holds};
use super::context::Context;
use super::setup::Account;
use super::{upload, view};
use crate::control::{Attachment, EventKind, Inbound, Verdict};

const NOTE: &[u8] = b"Firing starts at noon; bring the celadon test tiles.\n";
const NOTE_NAME: &str = "firing-notes.txt";
const RECIPE: &[u8] = &[0, 255, 13, 10, 46, 13, 10, 128, 61, 9, 200, 0, 7];
const RECIPE_NAME: &str = "celadon.bin";
const RECIPE_TYPE: &str = "application/octet-stream";
const OUTSIDE: &str = "odile@lanternworks.test";
const TIME_ZONE: &str = "UTC";
const UPLOADS: &str = "/v2/mail/uploads";
const APP_LEAVES_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

fn subject(context: &Context, topic: &str) -> String {
    format!("{topic} {}", context.world.run)
}

fn mailbox(account: &Account, name: &str) -> Value {
    json!({ "address": account.email, "name": name })
}

async fn send(from: &Account, body: &Value) -> Result<Value, Failure> {
    from.api
        .post("/v2/mail/send", body)
        .await?
        .expect(StatusCode::OK)?
        .json()
}

async fn attached(account: &Account, message: &str, filename: &str) -> Result<Vec<u8>, Failure> {
    let path = format!("/v2/mail/messages/{message}");
    let detail: Value = account
        .api
        .get(&path)
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let attachments = detail
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let attachment = view::find(&attachments, "filename", filename)
        .ok_or_else(|| Failure::new(format!("the message holds no attachment {filename}")))?;
    let id = view::string(attachment, "/id")?;
    Ok(account
        .api
        .get(&format!("{path}/attachments/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .body
        .to_vec())
}

async fn sent_and_received(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Kiln schedule");
    let sent = send(
        ana,
        &json!({
            "to": [mailbox(bo, "Bo Tanaka")],
            "subject": topic,
            "text": "Firing starts at noon.",
            "html": "<p>Firing starts at <b>noon</b>.</p>",
            "attachments": [{
                "filename": NOTE_NAME,
                "mediaType": "text/plain",
                "contentBase64": STANDARD.encode(NOTE),
            }],
        }),
    )
    .await?;
    let header = view::string(&sent, "/messageIdHeader")?;
    let copy = context.message(&ana.api, "sent", &topic).await?;
    let copy_id = view::string(&copy, "/id")?;
    let detail: Value = ana
        .api
        .get(&format!("/v2/mail/messages/{copy_id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the Sent copy's Message-ID",
        &view::string(&detail, "/messageIdHeader")?,
        &header,
    )?;
    equal(
        "the Sent copy's attachment",
        &attached(ana, &copy_id, NOTE_NAME).await?,
        &NOTE.to_vec(),
    )?;
    if let Some(control) = &context.control {
        let delivered = control.sent().await?;
        let provider = delivered
            .iter()
            .rev()
            .find(|sent| sent.subject == topic)
            .ok_or_else(|| Failure::new("the provider has no copy of the send"))?;
        equal(
            "the Message-ID the provider delivered",
            &provider.message_id.clone(),
            &Some(header.clone()),
        )?;
    }
    let received = context.message(&bo.api, "inbox", &topic).await?;
    let received_id = view::string(&received, "/id")?;
    let message: Value = bo
        .api
        .get(&format!("/v2/mail/messages/{received_id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the received sender",
        &view::string(&message, "/from/address")?,
        &ana.email,
    )?;
    holds(
        "the received text carries the body",
        view::string(&message, "/text")?.contains("Firing starts at noon."),
    )?;
    let raw = bo
        .api
        .get(&format!("/v2/mail/messages/{received_id}/raw"))
        .await?
        .expect(StatusCode::OK)?
        .body;
    holds(
        "the raw message carries the subject",
        String::from_utf8_lossy(&raw).contains(&topic),
    )?;
    let headers: Value = bo
        .api
        .get(&format!(
            "/v2/mail/messages/{received_id}/headers?name=Subject"
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the Subject header is answered",
        headers.to_string().contains(&topic),
    )
}

async fn finishes_without_its_app(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Kiln repair");
    let mail =
        json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "New elements." });
    let _ = tokio::time::timeout(APP_LEAVES_AFTER, send(ana, &mail)).await;
    context.message(&bo.api, "inbox", &topic).await?;
    context.message(&ana.api, "sent", &topic).await?;
    Ok(())
}

async fn replies_thread(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Glaze order");
    let first = send(
        ana,
        &json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "Twelve jars of celadon?" }),
    )
    .await?;
    let header = view::string(&first, "/messageIdHeader")?;
    context.message(&bo.api, "inbox", &topic).await?;
    let reply_topic = format!("Re: {topic}");
    send(
        bo,
        &json!({
            "to": [mailbox(ana, "Ana Rivas")],
            "subject": reply_topic,
            "text": "Twelve it is.",
            "inReplyTo": header,
            "references": [header],
        }),
    )
    .await?;
    let reply = context.message(&ana.api, "inbox", &reply_topic).await?;
    let original = context.message(&ana.api, "sent", &topic).await?;
    equal(
        "the reply's thread",
        &view::string(&reply, "/thread")?,
        &view::string(&original, "/thread")?,
    )?;
    let thread: Value = ana
        .api
        .get(&format!(
            "/v2/mail/threads/{}",
            view::string(&reply, "/thread")?
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the thread's messages",
        &thread
            .get("messages")
            .and_then(Value::as_array)
            .map(Vec::len),
        &Some(2),
    )
}

async fn to_oneself(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let topic = subject(context, "Note to self");
    send(
        ana,
        &json!({ "to": [mailbox(ana, "Ana Rivas")], "subject": topic, "text": "Order more wax." }),
    )
    .await?;
    let received = context.message(&ana.api, "inbox", &topic).await?;
    let sent = context.message(&ana.api, "sent", &topic).await?;
    holds(
        "the received copy is not the Sent copy",
        received["id"] != sent["id"],
    )?;
    equal(
        "the thread of the received copy",
        &received["thread"],
        &sent["thread"],
    )
}

async fn to_a_tagged_address(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Newsletter");
    let tagged = bo.email.replacen('@', "+kiln@", 1);
    send(
        ana,
        &json!({ "to": [{ "address": tagged }], "subject": topic, "text": "Kiln news." }),
    )
    .await?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    equal(
        "the address the message was sent to",
        &received["to"][0]["address"],
        &json!(tagged),
    )
}

async fn to_nobody(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let topic = subject(context, "Unaddressed");
    ana.api
        .post(
            "/v2/mail/send",
            &json!({ "subject": topic, "text": "For whom?" }),
        )
        .await?
        .expect(StatusCode::BAD_REQUEST)?;
    equal(
        "Sent copies of the refused message",
        &context.count(&ana.api, "sent", &topic).await?,
        &0,
    )
}

async fn listed_thread(account: &Account, folder: &str, id: &str) -> Result<Value, Failure> {
    let threads: Value = account
        .api
        .get(&format!("/v2/mail/threads?folder={folder}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    view::find(&view::items(&threads)?, "id", id)
        .cloned()
        .ok_or_else(|| Failure::new(format!("the conversations in {folder} lack {id}")))
}

async fn trashed_in_a_thread(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let topic = format!("Re: {}", subject(context, "Glaze order"));
    let reply = context.message(&ana.api, "inbox", &topic).await?;
    let id = view::string(&reply, "/id")?;
    let thread = view::string(&reply, "/thread")?;
    ana.api
        .delete(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the messages counted without the one in Trash",
        &listed_thread(ana, "sent", &thread).await?["messages"],
        &json!(1),
    )?;
    equal(
        "the messages Trash counts",
        &listed_thread(ana, "trash", &thread).await?["messages"],
        &json!(1),
    )?;
    let opened: Value = ana
        .api
        .get(&format!("/v2/mail/threads/{thread}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let mut folders: Vec<&str> = opened["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| message["folder"].as_str())
        .collect();
    folders.sort_unstable();
    equal(
        "the folders of the opened conversation",
        &folders,
        &vec!["sent", "trash"],
    )?;
    equal(
        "the markers while nothing is deleted for good",
        &opened["deleted"],
        &json!([]),
    )?;
    ana.api
        .delete(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let opened: Value = ana
        .api
        .get(&format!("/v2/mail/threads/{thread}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the messages left after one is deleted for good",
        &opened["messages"].as_array().map(Vec::len),
        &Some(1),
    )?;
    let markers = opened["deleted"].as_array().cloned().unwrap_or_default();
    equal(
        "the dates of the messages deleted for good",
        &markers.iter().map(|marker| &marker["date"]).collect(),
        &vec![&reply["date"]],
    )?;
    let fields: Vec<&str> = markers
        .iter()
        .filter_map(Value::as_object)
        .flat_map(serde_json::Map::keys)
        .map(String::as_str)
        .collect();
    equal(
        "the fields of a marker",
        &fields,
        &vec!["date", "deletedAt"],
    )?;
    discarded_reply(ana, &topic, &thread).await
}

async fn opened(account: &Account, thread: &str) -> Result<Value, Failure> {
    account
        .api
        .get(&format!("/v2/mail/threads/{thread}"))
        .await?
        .expect(StatusCode::OK)?
        .json()
}

async fn discarded_reply(account: &Account, topic: &str, thread: &str) -> Result<(), Failure> {
    let before = opened(account, thread).await?;
    let header = view::string(&before, "/messages/0/messageIdHeader")?;
    let draft: Value = account
        .api
        .post(
            "/v2/mail/drafts",
            &json!({
                "to": [{ "address": OUTSIDE }],
                "subject": topic,
                "text": "Never mind.",
                "inReplyTo": header,
                "references": [header],
            }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let draft = view::string(&draft, "/id")?;
    equal(
        "the messages with a reply being written",
        &opened(account, thread).await?["messages"]
            .as_array()
            .map(Vec::len),
        &Some(2),
    )?;
    account
        .api
        .delete(&format!("/v2/mail/drafts/{draft}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    account
        .api
        .delete(&format!("/v2/mail/messages/{draft}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    equal(
        "the conversation after the unsent reply is deleted for good",
        &opened(account, thread).await?,
        &before,
    )
}

async fn drafts(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Studio rota");
    let saved: Value = ana
        .api
        .post(
            "/v2/mail/drafts",
            &json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "Draft one." }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&saved, "/id")?;
    ana.api
        .put(
            &format!("/v2/mail/drafts/{id}"),
            &json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "Draft two." }),
        )
        .await?
        .expect(StatusCode::OK)?;
    let draft = context.message(&ana.api, "drafts", &topic).await?;
    equal("the draft's id", &view::string(&draft, "/id")?, &id)?;
    ana.api
        .post(&format!("/v2/mail/drafts/{id}/send"), &json!({}))
        .await?
        .expect(StatusCode::OK)?;
    context.message(&ana.api, "sent", &topic).await?;
    equal(
        "drafts left behind",
        &context.count(&ana.api, "drafts", &topic).await?,
        &0,
    )?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    let message: Value = bo
        .api
        .get(&format!(
            "/v2/mail/messages/{}",
            view::string(&received, "/id")?
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the sent draft carries its last text",
        view::string(&message, "/text")?.contains("Draft two."),
    )
}

async fn unread(account: &Account, folder: &str) -> Result<u64, Failure> {
    let counted: Value = account
        .api
        .get(&format!("/v2/mail/unread?folder={folder}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    counted["unread"]
        .as_u64()
        .ok_or_else(|| Failure::new(format!("the unread count is not a number: {counted}")))
}

async fn unread_counts(context: &Context) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let topic = subject(context, "Clay delivery");
    let (inbox, archive) = (unread(bo, "inbox").await?, unread(bo, "archive").await?);
    send(
        ana,
        &json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "At the back door." }),
    )
    .await?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    let path = format!("/v2/mail/messages/{}", view::string(&received, "/id")?);
    equal(
        "the unread count after a message arrives",
        &unread(bo, "inbox").await?,
        &(inbox + 1),
    )?;
    for (change, expected) in [
        (json!({ "read": true }), (inbox, archive)),
        (json!({ "read": false }), (inbox + 1, archive)),
        (json!({ "folder": "archive" }), (inbox, archive + 1)),
    ] {
        bo.api
            .patch(&path, &change)
            .await?
            .expect(StatusCode::NO_CONTENT)?;
        equal(
            &format!("the unread counts of inbox and archive after {change}"),
            &(unread(bo, "inbox").await?, unread(bo, "archive").await?),
            &expected,
        )?;
    }
    Ok(())
}

async fn looked_up(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let filed = context
        .message(&bo.api, "archive", &subject(context, "Clay delivery"))
        .await?;
    let received = context
        .message(&bo.api, "inbox", &subject(context, "Studio rota"))
        .await?;
    let absent = format!("absent-{}", context.world.run);
    let found: Value = bo
        .api
        .post(
            "/v2/mail/messages/lookup",
            &json!({ "ids": [received["id"], absent, filed["id"]] }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let found = view::items(&found)?;
    equal("the messages looked up", &found.len(), &2)?;
    for row in [received, filed] {
        equal(
            "the row looked up beside the one its folder lists",
            &view::find(&found, "id", &view::string(&row, "/id")?),
            &Some(&row),
        )?;
    }
    let ana = &context.world.accounts[0];
    let foreign: Value = ana
        .api
        .post(
            "/v2/mail/messages/lookup",
            &json!({ "ids": [found[0]["id"]] }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "another account's message looked up",
        &view::items(&foreign)?,
        &Vec::new(),
    )
}

async fn thrown_away(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let topic = subject(context, "Abandoned order");
    let saved: Value = bo
        .api
        .post(
            "/v2/mail/drafts",
            &json!({ "to": [{ "address": OUTSIDE }], "subject": topic, "text": "Never mind." }),
        )
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&saved, "/id")?;
    bo.api
        .delete(&format!("/v2/mail/drafts/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    context.message(&bo.api, "trash", &topic).await?;
    let absent = format!("absent-{}", context.world.run);
    let deleted: Value = bo
        .api
        .post("/v2/mail/messages/delete", &json!({ "ids": [id, absent] }))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the ids the deletion did not find",
        &deleted["missing"],
        &json!([absent]),
    )?;
    bo.api
        .get(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::NOT_FOUND)
        .map(|_| ())
}

async fn folders_and_flags(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let topic = subject(context, "Kiln schedule");
    let message = context.message(&bo.api, "inbox", &topic).await?;
    let id = view::string(&message, "/id")?;
    bo.api
        .patch(
            &format!("/v2/mail/messages/{id}"),
            &json!({ "read": true, "starred": true }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let flagged: Value = bo
        .api
        .get(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the flags",
        &(flagged["read"].clone(), flagged["starred"].clone()),
        &(json!(true), json!(true)),
    )?;
    let absent = format!("absent-{}", context.world.run);
    let moved: Value = bo
        .api
        .post(
            "/v2/mail/messages/batch",
            &json!({ "ids": [id, absent], "update": { "folder": "archive" } }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the ids the move did not find",
        &moved["missing"],
        &json!([absent]),
    )?;
    bo.api
        .patch(
            &format!("/v2/mail/messages/{absent}"),
            &json!({ "read": true }),
        )
        .await?
        .expect(StatusCode::NOT_FOUND)?;
    context.message(&bo.api, "archive", &topic).await?;
    bo.api
        .delete(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    context.message(&bo.api, "trash", &topic).await?;
    bo.api
        .patch(
            &format!("/v2/mail/messages/{id}"),
            &json!({ "read": false }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let restored: Value = bo
        .api
        .post(&format!("/v2/mail/messages/{id}/restore"), &json!({}))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the restored folder",
        &view::string(&restored, "/folder")?,
        &"archive".to_owned(),
    )?;
    let ids: Value = bo
        .api
        .get("/v2/mail/messages/ids?folder=archive")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the id listing holds the message",
        view::items(&ids)?.contains(&json!(id)),
    )
}

async fn search_and_changes(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let topic = subject(context, "Glaze order");
    let found: Value = ana
        .api
        .post(
            "/v2/mail/search",
            &json!({ "query": format!("subject:\"{topic}\""), "timeZone": TIME_ZONE }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the search finds the message",
        view::find(&view::items(&found)?, "subject", &topic).is_some(),
    )?;
    let threads: Value = ana
        .api
        .get("/v2/mail/threads?folder=sent")
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let reply = context
        .message(&ana.api, "inbox", &format!("Re: {topic}"))
        .await?;
    let threads = view::items(&threads)?;
    let thread = view::find(&threads, "id", &view::string(&reply, "/thread")?)
        .ok_or_else(|| Failure::new("the thread listing lacks the conversation"))?;
    equal(
        "the conversation's messages",
        &thread["messages"],
        &json!(2),
    )?;
    let changes: Value = ana
        .api
        .get(&format!("/v2/mail/changes?since={}", context.started))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    holds(
        "the change log records the new mail",
        view::items(&changes)?
            .iter()
            .any(|item| item["id"] == reply["id"] && item["kind"] == "created"),
    )
}

async fn delivery(context: &Context, kind: EventKind, status: &str) -> Result<(), Failure> {
    let (ana, bo) = (&context.world.accounts[0], &context.world.accounts[1]);
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, &format!("Delivery {status}"));
    send(
        ana,
        &json!({ "to": [mailbox(bo, "Bo Tanaka")], "subject": topic, "text": "Status check." }),
    )
    .await?;
    let copy = context.message(&ana.api, "sent", &topic).await?;
    let copy_id = view::string(&copy, "/id")?;
    let sent = eventually("the provider's copy", context.wait, || async {
        Ok(control
            .sent()
            .await?
            .into_iter()
            .rev()
            .find(|sent| sent.subject == topic))
    })
    .await?;
    if kind != EventKind::Delivered {
        context.message(&bo.api, "inbox", &topic).await?;
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        control.event(&sent.id, kind).await?;
    }
    let path = format!("/v2/mail/messages/{copy_id}");
    eventually(
        &format!("the delivery status {status}"),
        context.wait,
        || async {
            let message: Value = ana.api.get(&path).await?.expect(StatusCode::OK)?.json()?;
            Ok(
                (message.pointer("/delivery/status").and_then(Value::as_str) == Some(status))
                    .then_some(()),
            )
        },
    )
    .await
}

async fn sent_outside(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Glaze recipe");
    send(
        ana,
        &json!({
            "to": [{ "address": OUTSIDE, "name": "Odile Marchetti" }],
            "subject": topic,
            "text": "The recipe is attached.",
            "attachments": [{
                "filename": RECIPE_NAME,
                "mediaType": RECIPE_TYPE,
                "contentBase64": STANDARD.encode(RECIPE),
            }],
        }),
    )
    .await?;
    let sent = eventually("the provider's copy", context.wait, || async {
        Ok(control
            .sent()
            .await?
            .into_iter()
            .find(|sent| sent.subject == topic))
    })
    .await?;
    equal(
        "the recipients the provider was given",
        &sent.to.iter().filter(|to| to.contains(OUTSIDE)).count(),
        &1,
    )?;
    equal(
        "the attachments the provider was given",
        &sent.attachments,
        &vec![Attachment {
            filename: RECIPE_NAME.to_owned(),
            media_type: RECIPE_TYPE.to_owned(),
            content: STANDARD.encode(RECIPE),
        }],
    )
}

async fn uploaded_first(context: &Context) -> Result<(), Failure> {
    let ana = &context.world.accounts[0];
    let topic = subject(context, "Glaze recipe, uploaded");
    let declared = json!({
        "filename": RECIPE_NAME,
        "mediaType": RECIPE_TYPE,
        "size": RECIPE.len(),
    });
    let started: Value = ana
        .api
        .post(UPLOADS, &declared)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let id = view::string(&started, "/id")?;
    let message = json!({
        "to": [{ "address": OUTSIDE, "name": "Odile Marchetti" }],
        "subject": topic,
        "text": "The recipe is attached.",
        "attachments": [{ "upload": id }],
    });
    ana.api
        .post("/v2/mail/send", &message)
        .await?
        .expect(StatusCode::CONFLICT)?;
    upload::fill(context, ana, UPLOADS, &started, RECIPE).await?;
    upload::finish(ana, UPLOADS, &started)
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    let draft: Value = ana
        .api
        .post("/v2/mail/drafts", &message)
        .await?
        .expect(StatusCode::CREATED)?
        .json()?;
    let draft = format!("/v2/mail/drafts/{}", view::string(&draft, "/id")?);
    ana.api
        .put(&draft, &message)
        .await?
        .expect(StatusCode::OK)?;
    ana.api
        .delete(&format!("{UPLOADS}/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    ana.api
        .post(&format!("{draft}/send"), &json!({}))
        .await?
        .expect(StatusCode::OK)?;
    let copy = context.message(&ana.api, "sent", &topic).await?;
    equal(
        "the Sent copy's uploaded attachment",
        &attached(ana, &view::string(&copy, "/id")?, RECIPE_NAME).await?,
        &RECIPE.to_vec(),
    )?;
    let Some(control) = &context.control else {
        return Ok(());
    };
    let sent = eventually("the provider's copy", context.wait, || async {
        let sent = control.sent().await?;
        Ok(sent.into_iter().find(|sent| sent.subject == topic))
    })
    .await?;
    equal(
        "the uploaded attachment the provider was given",
        &sent.attachments,
        &vec![Attachment {
            filename: RECIPE_NAME.to_owned(),
            media_type: RECIPE_TYPE.to_owned(),
            content: STANDARD.encode(RECIPE),
        }],
    )
}

fn inbound_with_recipe(to: &Account, topic: &str, message_id: &str) -> String {
    STANDARD.encode(format!(
        "From: Odile Marchetti <{OUTSIDE}>\r\n\
         To: {}\r\n\
         Subject: {topic}\r\n\
         Date: {}\r\n\
         Message-ID: <{message_id}@lanternworks.test>\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"kiln-shelf\"\r\n\
         \r\n\
         --kiln-shelf\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         The recipe came back with notes.\r\n\
         --kiln-shelf\r\n\
         Content-Type: {RECIPE_TYPE}; name=\"{RECIPE_NAME}\"\r\n\
         Content-Disposition: attachment; filename=\"{RECIPE_NAME}\"\r\n\
         Content-Transfer-Encoding: base64\r\n\
         \r\n\
         {}\r\n\
         --kiln-shelf--\r\n",
        to.email,
        jiff::Timestamp::now().strftime("%a, %d %b %Y %H:%M:%S +0000"),
        STANDARD.encode(RECIPE),
    ))
}

async fn received_from_outside(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Annotated recipe");
    control
        .inbound(&Inbound {
            raw: inbound_with_recipe(bo, &topic, &format!("recipe-{}", context.world.run)),
            from: OUTSIDE.to_owned(),
            recipients: vec![bo.email.clone()],
            verdict: Verdict::Clean,
        })
        .await?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    equal(
        "the received attachment",
        &attached(bo, &view::string(&received, "/id")?, RECIPE_NAME).await?,
        &RECIPE.to_vec(),
    )
}

async fn received_with_broken_headers(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Clay order");
    let raw = format!(
        "From: Odile Marchetti <{OUTSIDE}>\r\n\
         To: {}\r\n\
         Cc: Undisclosed <not-an-address>\r\n\
         Subject: {topic}\r\n\
         Date: sometime on Thursday\r\n\
         Message-ID: <clay-{}@lanternworks.test>\r\n\
         \r\n\
         Ten bags of stoneware.\r\n",
        bo.email, context.world.run,
    );
    control
        .inbound(&Inbound {
            raw: STANDARD.encode(raw),
            from: OUTSIDE.to_owned(),
            recipients: vec![bo.email.clone()],
            verdict: Verdict::Clean,
        })
        .await?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    let message: Value = bo
        .api
        .get(&format!(
            "/v2/mail/messages/{}",
            view::string(&received, "/id")?
        ))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the sender of a message with broken headers",
        &view::string(&message, "/from/address")?,
        &OUTSIDE.to_owned(),
    )?;
    holds(
        "the message with broken headers keeps its text",
        view::string(&message, "/text")?.contains("Ten bags of stoneware."),
    )
}

async fn delivered_to_a_hidden_address(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Guild digest");
    let raw = format!(
        "From: Odile Marchetti <{OUTSIDE}>\r\n\
         To: guild@lanternworks.test\r\n\
         Subject: {topic}\r\n\
         Date: {}\r\n\
         Message-ID: <guild-{}@lanternworks.test>\r\n\
         \r\n\
         Four kilns for sale.\r\n",
        jiff::Timestamp::now().strftime("%a, %d %b %Y %H:%M:%S +0000"),
        context.world.run,
    );
    let hidden = bo.email.replacen('@', "+guild@", 1);
    control
        .inbound(&Inbound {
            raw: STANDARD.encode(raw),
            from: OUTSIDE.to_owned(),
            recipients: vec![hidden.clone()],
            verdict: Verdict::Clean,
        })
        .await?;
    let received = context.message(&bo.api, "inbox", &topic).await?;
    let id = view::string(&received, "/id")?;
    let message: Value = bo
        .api
        .get(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    equal(
        "the address the message was delivered to",
        &message["deliveredTo"],
        &json!([hidden]),
    )?;
    let found: Value = bo
        .api
        .post(
            "/v2/mail/search",
            &json!({ "query": format!("deliveredto:{hidden}"), "timeZone": TIME_ZONE }),
        )
        .await?
        .expect(StatusCode::OK)?
        .json()?;
    let found: Vec<Value> = view::items(&found)?
        .iter()
        .map(|message| message["id"].clone())
        .collect();
    equal(
        "the messages found by that address",
        &found,
        &vec![json!(id)],
    )
}

fn inbound_raw(to: &Account, topic: &str, message_id: &str) -> String {
    let raw = format!(
        "From: Odile Marchetti <odile@lanternworks.test>\r\n\
         To: {}\r\n\
         Subject: {topic}\r\n\
         Date: {}\r\n\
         Message-ID: <{message_id}@lanternworks.test>\r\n\
         \r\n\
         The kiln shelves are ready for pickup.\r\n",
        to.email,
        jiff::Timestamp::now().strftime("%a, %d %b %Y %H:%M:%S +0000"),
    );
    STANDARD.encode(raw)
}

async fn verdict(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Shelf pickup");
    control
        .inbound(&Inbound {
            raw: inbound_raw(bo, &topic, &format!("shelf-{}", context.world.run)),
            from: OUTSIDE.to_owned(),
            recipients: vec![bo.email.clone()],
            verdict: Verdict::Spam,
        })
        .await?;
    context.message(&bo.api, "spam", &topic).await.map(|_| ())
}

async fn redelivery(context: &Context) -> Result<(), Failure> {
    let bo = &context.world.accounts[1];
    let control = context
        .control
        .as_ref()
        .ok_or_else(|| Failure::new("no control API"))?;
    let topic = subject(context, "Tile delivery");
    let accepted = control
        .inbound(&Inbound {
            raw: inbound_raw(bo, &topic, &format!("tile-{}", context.world.run)),
            from: OUTSIDE.to_owned(),
            recipients: vec![bo.email.clone()],
            verdict: Verdict::Clean,
        })
        .await?;
    context.message(&bo.api, "inbox", &topic).await?;
    control.redeliver(&accepted.id).await?;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    equal(
        "copies of the redelivered message",
        &context.count(&bo.api, "inbox", &topic).await?,
        &1,
    )
}

pub async fn run(context: &Context, report: &mut Report) {
    report.record(
        "mail: a send reaches its recipient",
        sent_and_received(context).await,
    );
    report.record(
        "mail: a send is finished though its app has gone",
        finishes_without_its_app(context).await,
    );
    report.record(
        "mail: a reply joins the thread",
        replies_thread(context).await,
    );
    report.record(
        "mail: a draft is saved, updated and sent",
        drafts(context).await,
    );
    report.record(
        "mail: a file is uploaded, then attached to a draft and sent",
        uploaded_first(context).await,
    );
    report.record(
        "mail: a draft and a message are thrown away",
        thrown_away(context).await,
    );
    report.record(
        "mail: flags, folders and restore",
        folders_and_flags(context).await,
    );
    report.record(
        "mail: the unread count follows arrivals, reading and moves",
        unread_counts(context).await,
    );
    report.record(
        "mail: messages are looked up by id across folders",
        looked_up(context).await,
    );
    report.record(
        "mail: search, threads and changes",
        search_and_changes(context).await,
    );
    report.record(
        "mail: a conversation leaves out Trash and marks what is deleted for good",
        trashed_in_a_thread(context).await,
    );
    report.record(
        "mail: a message to oneself is sent and received",
        to_oneself(context).await,
    );
    report.record(
        "mail: a tagged address reaches its account",
        to_a_tagged_address(context).await,
    );
    report.record(
        "mail: a message to nobody is refused",
        to_nobody(context).await,
    );
    let Some(control) = &context.control else {
        for name in [
            "attachments to and from outside",
            "broken headers",
            "delivery to a hidden address",
            "delivery events",
            "spam verdict",
            "redelivery",
        ] {
            report.skip(&format!("mail: {name}"), "no control API was given");
        }
        return;
    };
    report.record(
        "mail: an attachment is sent outside whole",
        sent_outside(context).await,
    );
    report.record(
        "mail: an attachment from outside arrives whole",
        received_from_outside(context).await,
    );
    report.record(
        "mail: a message is found by the hidden address it was delivered to",
        delivered_to_a_hidden_address(context).await,
    );
    report.record(
        "mail: a message with broken headers arrives",
        received_with_broken_headers(context).await,
    );
    let features = control.features.clone();
    for (kind, status) in [
        (EventKind::Delivered, "delivered"),
        (EventKind::Bounced, "bounced"),
        (EventKind::Failed, "failed"),
    ] {
        let name = format!("mail: a {status} event reaches the Sent copy");
        if features.events.contains(&kind) {
            report.record(&name, delivery(context, kind, status).await);
        } else {
            report.skip(&name, "the provider reports no such event");
        }
    }
    if features.verdicts {
        report.record(
            "mail: a failed verdict files the message in Spam",
            verdict(context).await,
        );
    } else {
        report.skip("mail: spam verdict", "the provider gives no verdicts");
    }
    if features.redelivery {
        report.record(
            "mail: a redelivered message is stored once",
            redelivery(context).await,
        );
    } else {
        report.skip("mail: redelivery", "the provider cannot redeliver");
    }
}
