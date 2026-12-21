use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::check::{Failure, Report, equal, eventually, holds};
use super::context::Context;
use super::setup::Account;
use super::view;
use crate::control::{EventKind, Inbound, Verdict};

const NOTE: &[u8] = b"Firing starts at noon; bring the celadon test tiles.\n";
const TIME_ZONE: &str = "UTC";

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
                "filename": "firing-notes.txt",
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
    let attachments = message
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let attachment = view::find(&attachments, "filename", "firing-notes.txt")
        .ok_or_else(|| Failure::new("the attachment did not arrive"))?;
    let attachment_id = view::string(attachment, "/id")?;
    let bytes = bo
        .api
        .get(&format!(
            "/v2/mail/messages/{received_id}/attachments/{attachment_id}"
        ))
        .await?
        .expect(StatusCode::OK)?
        .body;
    equal("the attachment's bytes", &bytes.to_vec(), &NOTE.to_vec())?;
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
    bo.api
        .post(
            "/v2/mail/messages/batch",
            &json!({ "ids": [id], "update": { "folder": "archive" } }),
        )
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    context.message(&bo.api, "archive", &topic).await?;
    bo.api
        .delete(&format!("/v2/mail/messages/{id}"))
        .await?
        .expect(StatusCode::NO_CONTENT)?;
    context.message(&bo.api, "trash", &topic).await?;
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
    holds(
        "the thread listing holds the conversation",
        !view::items(&threads)?.is_empty(),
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
            .any(|item| item.get("kind").and_then(Value::as_str) == Some("created")),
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
            from: "odile@lanternworks.test".to_owned(),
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
            from: "odile@lanternworks.test".to_owned(),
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
        "mail: a reply joins the thread",
        replies_thread(context).await,
    );
    report.record(
        "mail: a draft is saved, updated and sent",
        drafts(context).await,
    );
    report.record(
        "mail: flags, folders and restore",
        folders_and_flags(context).await,
    );
    report.record(
        "mail: search, threads and changes",
        search_and_changes(context).await,
    );
    let Some(control) = &context.control else {
        for name in ["delivery events", "spam verdict", "redelivery"] {
            report.skip(&format!("mail: {name}"), "no control API was given");
        }
        return;
    };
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
