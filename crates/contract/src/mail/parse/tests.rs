use super::*;
use crate::mail::HeaderNameError;

const FROM: &str = "From: Odile Marchetti <odile@lanternworks.net>";
const TO: &str = "To: Tomas Brandvold <tomas@quillfeather.org>";
const SUBJECT: &str = "Subject: Kiln schedule";
const DATE: &str = "Date: Tue, 15 Sep 2026 09:30:00 +0200";
const ID: &str = "Message-ID: <kiln-7@lanternworks.net>";

fn raw(headers: &[&str], body: &str) -> Vec<u8> {
    format!("{}\r\n\r\n{body}", headers.join("\r\n")).into_bytes()
}

fn plain(extra: &[&str]) -> Vec<u8> {
    let mut headers = vec![FROM, TO, SUBJECT, DATE, ID];
    headers.extend_from_slice(extra);
    raw(&headers, "Firing starts at noon.\r\n")
}

fn header_text(value: &str) -> HeaderText {
    value.parse().unwrap()
}

fn id(value: &str) -> MessageIdHeader {
    value.parse().unwrap()
}

#[test]
fn the_sender_is_read_with_its_name() {
    assert_eq!(
        parse_mail(&plain(&[])).map(|mail| mail.head.from),
        Ok(Mailbox {
            address: "odile@lanternworks.net".parse().unwrap(),
            name: Some(header_text("Odile Marchetti")),
        })
    );
}

#[test]
fn the_date_is_read_as_an_instant() {
    assert_eq!(
        parse_mail(&plain(&[])).map(|mail| mail.date),
        Ok(Some("2026-09-15T07:30:00Z".parse().unwrap()))
    );
}

#[test]
fn bytes_that_are_not_a_message_are_refused() {
    assert_eq!(parse_mail(b""), Err(ParseError::NotMessage));
}

fn sender(headers: &[&str]) -> String {
    parse_mail(&raw(headers, "Hello.\r\n"))
        .unwrap()
        .head
        .from
        .address
        .to_string()
}

#[test]
fn the_first_readable_from_names_the_sender() {
    let two = "From: odile@lanternworks.net, ines@lanternworks.net";
    let other = "From: Ines Lacroix <ines@lanternworks.net>";
    assert_eq!(
        [
            sender(&[two, TO, SUBJECT, DATE, ID]),
            sender(&[FROM, TO, SUBJECT, DATE, ID, other]),
            sender(&["From: <>", other, TO, DATE]),
        ],
        [
            "odile@lanternworks.net",
            "odile@lanternworks.net",
            "ines@lanternworks.net",
        ]
    );
}

#[test]
fn a_message_without_a_readable_from_falls_back_to_its_sender_header_and_then_to_a_placeholder() {
    assert_eq!(
        [
            sender(&[TO, SUBJECT, DATE, "Sender: desk@lanternworks.net"]),
            sender(&["From: <>", TO, SUBJECT, DATE]),
        ],
        ["desk@lanternworks.net", "unknown@sender.invalid"]
    );
}

#[test]
fn a_date_that_cannot_be_read_is_left_out() {
    let date = |headers: &[&str]| parse_mail(&raw(headers, "Hello.\r\n")).unwrap().date;
    assert_eq!(
        [
            date(&[FROM, TO, SUBJECT, ID]),
            date(&[FROM, "Date: sometime next week"]),
            date(&[FROM, "Date: Tue, 15 Sep 2026 25:30:00 +0200"]),
            date(&[FROM, "Date: Tue, 15 Sep 9999 09:30:00 +0200"]),
        ],
        [None; 4]
    );
}

#[test]
fn the_first_readable_date_is_kept() {
    let mail = parse_mail(&raw(
        &[FROM, "Date: sometime next week", DATE],
        "Hello.\r\n",
    ))
    .unwrap();
    assert_eq!(mail.date, Some("2026-09-15T07:30:00Z".parse().unwrap()));
}

#[test]
fn control_characters_in_text_become_spaces() {
    let mail = parse_mail(&raw(
        &[
            "From: =?utf-8?q?Odile=0AMarchetti?= <odile@lanternworks.net>",
            TO,
            "Subject: =?utf-8?q?Kiln=0A=07schedule?=",
            DATE,
            "MIME-Version: 1.0",
            "Content-Type: multipart/mixed; boundary=shelf",
        ],
        "--shelf\r\nContent-Type: application/pdf\r\n\
         Content-Disposition: attachment; filename=\"=?utf-8?q?rota=0A.pdf?=\"\r\n\r\nx\r\n--shelf--\r\n",
    ))
    .unwrap();
    assert_eq!(
        (
            mail.head.from.name,
            mail.head.subject,
            mail.attachments[0].filename.clone()
        ),
        (
            Some(header_text("Odile Marchetti")),
            header_text("Kiln  schedule"),
            Some(header_text("rota .pdf"))
        )
    );
}

#[test]
fn text_over_the_limit_is_cut_between_characters() {
    let subject = format!("Subject: {}", "\u{e9}".repeat(600));
    let mail = parse_mail(&raw(&[FROM, &subject, DATE], "Hello.\r\n")).unwrap();
    assert_eq!(mail.head.subject, header_text(&"\u{e9}".repeat(499)));
}

#[test]
fn unreadable_entries_are_left_out_of_a_list() {
    let mail = parse_mail(&raw(
        &[
            FROM,
            "To: Bob, Tomas Brandvold <tomas@quillfeather.org>",
            "Cc: not-an-address",
            DATE,
            "References: <glaze 1@lanternworks.net> <glaze-2@lanternworks.net>",
        ],
        "Hello.\r\n",
    ))
    .unwrap();
    assert_eq!(
        (
            mail.head
                .to
                .iter()
                .map(|to| to.address.to_string())
                .collect::<Vec<_>>(),
            mail.body.cc,
            mail.body.references,
        ),
        (
            vec!["tomas@quillfeather.org".to_owned()],
            Vec::new(),
            vec![id("<glaze-2@lanternworks.net>")],
        )
    );
}

#[test]
fn the_thread_key_is_the_first_reference() {
    let mail = parse_mail(&plain(&[
        "In-Reply-To: <glaze-2@lanternworks.net>",
        "References: <glaze-1@lanternworks.net> <glaze-2@lanternworks.net>",
    ]))
    .unwrap();
    assert_eq!(mail.thread_key, Some(id("<glaze-1@lanternworks.net>")));
}

#[test]
fn the_thread_key_falls_back_to_in_reply_to() {
    let mail = parse_mail(&plain(&["In-Reply-To: <glaze-2@lanternworks.net>"])).unwrap();
    assert_eq!(mail.thread_key, Some(id("<glaze-2@lanternworks.net>")));
}

#[test]
fn the_thread_key_falls_back_to_the_message_id() {
    assert_eq!(
        parse_mail(&plain(&[])).map(|mail| mail.thread_key),
        Ok(Some(id("<kiln-7@lanternworks.net>")))
    );
}

#[test]
fn the_snippet_is_the_visible_text_of_the_html() {
    let html = "<html><head><title>Ignored</title><style>p { color: red }</style></head>\
                <body><p>Firing&nbsp;starts\u{200B} at   <b>noon</b></p></body></html>";
    let body = format!(
        "--b1\r\nContent-Type: text/plain\r\n\r\nPlain version.\r\n\
         --b1\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n--b1--\r\n"
    );
    let mail = parse_mail(&raw(
        &[
            FROM,
            TO,
            SUBJECT,
            DATE,
            ID,
            "MIME-Version: 1.0",
            "Content-Type: multipart/alternative; boundary=b1",
        ],
        &body,
    ))
    .unwrap();
    assert_eq!(mail.snippet, "Firing starts at noon");
}

#[test]
fn the_snippet_is_the_text_when_there_is_no_html() {
    assert_eq!(
        parse_mail(&raw(
            &[FROM, TO, SUBJECT, DATE, ID],
            "  Firing\r\n\r\nstarts \u{FEFF}at noon.  \r\n"
        ))
        .map(|mail| mail.snippet),
        Ok("Firing starts at noon.".to_owned())
    );
}

#[test]
fn the_snippet_is_cut_at_the_limit_in_characters() {
    let text = "é".repeat(SNIPPET_CHARS + 1);
    assert_eq!(
        parse_mail(&raw(
            &[
                FROM,
                TO,
                SUBJECT,
                DATE,
                ID,
                "Content-Type: text/plain; charset=utf-8"
            ],
            &text
        ))
        .map(|mail| mail.snippet.chars().count()),
        Ok(SNIPPET_CHARS)
    );
}

#[test]
fn a_body_is_cut_at_the_limit() {
    let text = "k".repeat(MAX_BODY_CHARS + 1);
    assert_eq!(
        parse_mail(&raw(&[FROM, TO, SUBJECT, DATE, ID], &text))
            .map(|mail| mail.body.text.map(|text| text.len())),
        Ok(Some(MAX_BODY_CHARS))
    );
}

#[test]
fn an_attachment_keeps_its_name_type_and_bytes() {
    let body = "--b2\r\nContent-Type: text/plain\r\n\r\nSee the plan.\r\n\
                --b2\r\nContent-Type: application/pdf; name=\"kiln-plan.pdf\"\r\n\
                Content-Disposition: attachment; filename=\"kiln-plan.pdf\"\r\n\
                Content-Transfer-Encoding: base64\r\n\r\nJVBERi1raWxu\r\n--b2--\r\n";
    let mail = parse_mail(&raw(
        &[
            FROM,
            TO,
            SUBJECT,
            DATE,
            ID,
            "MIME-Version: 1.0",
            "Content-Type: multipart/mixed; boundary=b2",
        ],
        body,
    ))
    .unwrap();
    assert_eq!(
        mail.attachments,
        vec![ParsedAttachment {
            filename: Some(header_text("kiln-plan.pdf")),
            media_type: "application/pdf".parse().unwrap(),
            content_id: None,
            inline: false,
            calendar_method: None,
            bytes: Bytes::from_static(b"%PDF-kiln"),
        }]
    );
}

#[test]
fn an_inline_image_keeps_its_content_id() {
    let body = "--b3\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:logo-3@lanternworks.net\">\r\n\
                --b3\r\nContent-Type: image/png\r\nContent-ID: <logo-3@lanternworks.net>\r\n\
                Content-Disposition: inline\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw==\r\n--b3--\r\n";
    let mail = parse_mail(&raw(
        &[
            FROM,
            TO,
            SUBJECT,
            DATE,
            ID,
            "MIME-Version: 1.0",
            "Content-Type: multipart/related; boundary=b3",
        ],
        body,
    ))
    .unwrap();
    assert_eq!(
        mail.attachments
            .iter()
            .map(|a| (a.content_id.clone(), a.inline))
            .collect::<Vec<_>>(),
        vec![(Some(header_text("logo-3@lanternworks.net")), true)]
    );
}

#[test]
fn one_click_unsubscribe_is_read() {
    let mail = parse_mail(&plain(&[
        "List-Unsubscribe: <https://lanternworks.net/u/7>, <mailto:leave@lanternworks.net>",
        "List-Unsubscribe-Post: List-Unsubscribe=One-Click",
    ]))
    .unwrap();
    assert_eq!(
        mail.unsubscribe,
        Some(Unsubscribe {
            url: Some("https://lanternworks.net/u/7".to_owned()),
            mailto: Some("mailto:leave@lanternworks.net".to_owned()),
            one_click: true,
        })
    );
}

#[test]
fn the_snippet_starts_at_the_body() {
    let html = "<html>Preheader text<body><p>Firing starts at noon</p></body></html>";
    assert_eq!(
        parse_mail(&raw(
            &[FROM, TO, SUBJECT, DATE, ID, "Content-Type: text/html"],
            html
        ))
        .map(|mail| mail.snippet),
        Ok("Firing starts at noon".to_owned())
    );
}

fn slice(raw: &[u8], range: std::ops::Range<u32>) -> &[u8] {
    &raw[usize::try_from(range.start).unwrap()..usize::try_from(range.end).unwrap()]
}

#[test]
fn every_header_is_kept_in_order_with_lowercase_names() {
    let names: Vec<(u32, String)> =
        parse_mail(&plain(&["List-Id: Kiln crew <kiln.lanternworks.net>"]))
            .unwrap()
            .header_block
            .headers
            .into_iter()
            .map(|header| (header.position, String::from(header.name)))
            .collect();
    assert_eq!(
        names,
        [
            (0, "from".to_owned()),
            (1, "to".to_owned()),
            (2, "subject".to_owned()),
            (3, "date".to_owned()),
            (4, "message-id".to_owned()),
            (5, "list-id".to_owned()),
        ]
    );
}

#[test]
fn the_header_block_spans_the_headers_and_the_blank_line() {
    let raw = plain(&[]);
    let block = parse_mail(&raw).unwrap().header_block;
    assert_eq!(
        slice(&raw, block.range),
        format!("{FROM}\r\n{TO}\r\n{SUBJECT}\r\n{DATE}\r\n{ID}\r\n\r\n").as_bytes()
    );
}

#[test]
fn an_encoded_header_is_decoded_and_keeps_its_bytes_as_written() {
    let raw = plain(&["X-Kiln-Note: =?UTF-8?Q?Gl=C3=A4ze?=\r\n second firing"]);
    let header = parse_mail(&raw)
        .unwrap()
        .header_block
        .headers
        .into_iter()
        .find(|header| header.name.as_str() == "x-kiln-note")
        .unwrap();
    assert_eq!(
        (
            header.value.as_str(),
            slice(&raw, header.name_range),
            slice(&raw, header.raw),
        ),
        (
            "Gläze second firing",
            b"X-Kiln-Note".as_slice(),
            b" =?UTF-8?Q?Gl=C3=A4ze?=\r\n second firing\r\n".as_slice(),
        )
    );
}

#[test]
fn a_header_with_a_space_in_its_name_is_kept_as_invalid_with_its_reason() {
    let raw = plain(&["X Kiln: hot", "X-Kiln: warm"]);
    let block = parse_mail(&raw).unwrap().header_block;
    let invalid: Vec<(u32, &[u8], &[u8], HeaderNameError)> = block
        .invalid
        .iter()
        .map(|header| {
            (
                header.position,
                slice(&raw, header.name_range.clone()),
                slice(&raw, header.raw.clone()),
                header.reason.clone(),
            )
        })
        .collect();
    let next = block.headers.last().map(|header| header.position);
    assert_eq!(
        (invalid, next),
        (
            vec![(
                5,
                b"X Kiln".as_slice(),
                b" hot\r\n".as_slice(),
                HeaderNameError::Character
            )],
            Some(6)
        )
    );
}

#[test]
fn a_calendar_part_beside_the_text_is_a_file_that_keeps_its_method() {
    let raw = b"From: Odile <odile@lanternworks.net>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/alternative; boundary=\"kiln\"\r\n\
\r\n\
--kiln\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Firing at noon.\r\n\
--kiln\r\n\
Content-Type: text/calendar; method=request; name=\"invite.ics\"\r\n\
\r\n\
BEGIN:VCALENDAR\r\n\
--kiln--\r\n";
    let parsed = parse_mail(raw).unwrap();
    let file = parsed.attachments.first().unwrap();
    assert_eq!(
        (
            parsed.body.text.as_deref().map(str::trim),
            file.filename.as_ref().map(HeaderText::as_str),
            file.media_type.as_str(),
            file.sent_type(),
        ),
        (
            Some("Firing at noon."),
            Some("invite.ics"),
            "text/calendar",
            "text/calendar; charset=utf-8; method=REQUEST".to_owned(),
        )
    );
}

#[test]
fn the_headers_alone_read_as_they_do_with_the_whole_message() {
    let raw = b"Authentication-Results: mx.cloudflare.net; dmarc=fail\r\n\
From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
Bad Name: refused\r\n\
Content-Type: multipart/mixed; boundary=glaze\r\n\
\r\n\
--glaze\r\n\
Content-Type: text/plain\r\n\
\r\n\
Firing starts at noon.\r\n\
--glaze--\r\n";
    assert_eq!(
        parse_headers(raw).unwrap(),
        parse_mail(raw).unwrap().header_block
    );
}
