use bytes::Bytes;

use super::{Cursor, PageError, ReceivedEmail, State};

fn received(id: &str) -> ReceivedEmail {
    ReceivedEmail {
        id: id.to_owned(),
        from: "Odile Marchetti <odile@lanternworks.net>".to_owned(),
        to: vec!["ana.rivas@kilnworks.test".to_owned()],
        cc: vec!["bo.tanaka@kilnworks.test".to_owned()],
        reply_to: vec!["glaze@lanternworks.net".to_owned()],
        received_for: vec!["ana.rivas@kilnworks.test".to_owned()],
        subject: "Kiln schedule".to_owned(),
        message_id: format!("<{id}@lanternworks.net>"),
        headers: std::collections::BTreeMap::new(),
        dmarc: "pass",
        raw: Bytes::from_static(b"Subject: Kiln schedule\r\n\r\nNoon.\r\n"),
        created_at: "2026-03-03T09:30:00Z".to_owned(),
    }
}

fn state() -> State {
    State {
        received: ["glaze-1", "glaze-2", "glaze-3", "glaze-4", "glaze-5"]
            .into_iter()
            .map(received)
            .collect(),
        ..State::default()
    }
}

fn ids<'a>(page: &'a (Vec<&'a ReceivedEmail>, bool)) -> (Vec<&'a str>, bool) {
    (
        page.0.iter().map(|email| email.id.as_str()).collect(),
        page.1,
    )
}

#[test]
fn the_first_page_lists_the_newest_mail_first() {
    let state = state();
    assert_eq!(
        ids(&state.page(2, &Cursor::Start).unwrap()),
        (vec!["glaze-5", "glaze-4"], true)
    );
}

#[test]
fn after_pages_towards_older_mail() {
    let state = state();
    assert_eq!(
        ids(&state.page(2, &Cursor::After("glaze-3".to_owned())).unwrap()),
        (vec!["glaze-2", "glaze-1"], false)
    );
}

#[test]
fn before_pages_towards_newer_mail() {
    let state = state();
    assert_eq!(
        ids(&state
            .page(2, &Cursor::Before("glaze-2".to_owned()))
            .unwrap()),
        (vec!["glaze-4", "glaze-3"], true)
    );
}

#[test]
fn an_unknown_cursor_is_refused() {
    let state = state();
    assert_eq!(
        state.page(2, &Cursor::After("glaze-9".to_owned())),
        Err(PageError::UnknownCursor("glaze-9".to_owned()))
    );
}
