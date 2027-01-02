use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use bytes::Bytes;
use resend_rs::ConfigBuilder;

use super::*;

const BUILT: &[u8] = b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Message-ID: <kiln-7@quillfeather.org>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n";

async fn sent(answers: &'static [(u16, &'static str)]) -> (Option<String>, usize) {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = reads.clone();
    let read = move || {
        let index = counted.fetch_add(1, Ordering::SeqCst);
        let (status, body) = answers[index.min(answers.len() - 1)];
        async move { (StatusCode::from_u16(status).unwrap(), body) }
    };
    let router = Router::new()
        .route("/emails", post(|| async { "{\"id\":\"send-7\"}" }))
        .route("/emails/send-7", get(read));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let config = ConfigBuilder::new("re_kiln_key").base_url(url.parse().unwrap());
    let sender = ResendSender::new(Arc::new(Resend::with_config(config.build())));
    let account = AccountId::try_from("account-ana".to_owned()).unwrap();
    let file = MessageFile::parse(Bytes::from_static(BUILT)).unwrap();
    let receipt = sender.send(&account, &file).await.unwrap();
    assert_eq!(receipt.provider_id, "send-7");
    let header = receipt.message_id.map(|header| header.as_str().to_owned());
    (header, reads.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_sent_message_gets_the_message_id_resend_assigns_a_moment_later() {
    let answers = &[
        (
            404,
            r#"{"statusCode":404,"name":"not_found","message":"Email not found"}"#,
        ),
        (
            200,
            r#"{"id":"send-7","message_id":null,"from":"ana.rivas@quillfeather.org","to":["odile@lanternworks.net"],"created_at":"2026-03-04 12:00:00+00","subject":"Kiln schedule","html":null,"text":"Firing starts at noon.","bcc":[],"cc":[],"reply_to":[],"scheduled_at":null,"tags":[],"last_event":"queued"}"#,
        ),
        (
            200,
            r#"{"id":"send-7","message_id":"<0100019c-glaze@email.amazonses.com>","from":"ana.rivas@quillfeather.org","to":["odile@lanternworks.net"],"created_at":"2026-03-04 12:00:00+00","subject":"Kiln schedule","html":null,"text":"Firing starts at noon.","bcc":[],"cc":[],"reply_to":[],"scheduled_at":null,"tags":[],"last_event":"sent"}"#,
        ),
    ];
    assert_eq!(
        sent(answers).await,
        (Some("<0100019c-glaze@email.amazonses.com>".to_owned()), 3)
    );
}

#[tokio::test]
async fn a_message_resend_suppressed_is_not_waited_for() {
    let answers = &[(
        200,
        r#"{"id":"send-7","message_id":null,"from":"ana.rivas@quillfeather.org","to":["odile@lanternworks.net"],"created_at":"2026-03-04 12:00:00+00","subject":"Kiln schedule","html":null,"text":"Firing starts at noon.","bcc":[],"cc":[],"reply_to":[],"scheduled_at":null,"tags":[],"last_event":"suppressed"}"#,
    )];
    assert_eq!(sent(answers).await, (None, 1));
}

#[tokio::test]
async fn a_key_that_may_not_read_mail_is_not_tried_again() {
    let answers = &[(
        401,
        r#"{"statusCode":401,"name":"restricted_api_key","message":"This API key is restricted to only send emails"}"#,
    )];
    assert_eq!(sent(answers).await, (None, 1));
}
