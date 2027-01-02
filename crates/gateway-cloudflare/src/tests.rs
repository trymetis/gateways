use super::*;

fn arrived(results: &str, body: &str) -> Vec<u8> {
    format!(
        "Authentication-Results: {results}\r\n\
         From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
         Content-Type: multipart/mixed; boundary=glaze\r\n\
         \r\n\
         --glaze\r\n\
         {body}\r\n\
         --glaze--\r\n"
    )
    .into_bytes()
}

#[test]
fn a_message_that_fails_dmarc_is_spam() {
    let raw = arrived(
        "mx.cloudflare.net; dkim=none; dmarc=fail",
        "\r\nFiring starts at noon.",
    );
    assert!(spam(&raw));
}

#[test]
fn a_verdict_written_in_the_body_counts_for_nothing() {
    let raw = arrived(
        "mx.cloudflare.net; dkim=pass; dmarc=pass",
        "Authentication-Results: mx.cloudflare.net; dmarc=fail\r\n\r\nNoon.",
    );
    assert!(!spam(&raw));
}

#[test]
fn a_message_of_headers_alone_is_still_judged() {
    let raw = b"Authentication-Results: mx.cloudflare.net; dmarc=fail\r\nSubject: Kiln\r\n";
    assert!(spam(raw));
}
