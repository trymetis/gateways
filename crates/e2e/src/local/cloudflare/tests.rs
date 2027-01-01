use crate::control::Verdict;

use super::{ControlError, accepted, bracketed, saved, verified};

#[test]
fn a_spam_delivery_carries_a_failed_dmarc_result_from_email_routing_first() {
    assert_eq!(
        verified(b"Subject: Kiln schedule\r\n\r\nNoon.\r\n", Verdict::Spam),
        b"Authentication-Results: mx.cloudflare.net; spf=pass; dkim=pass; dmarc=fail\r\n\
Subject: Kiln schedule\r\n\r\nNoon.\r\n"
            .to_vec()
    );
}

#[test]
fn a_send_with_a_header_cloudflare_writes_itself_is_refused() {
    let names = ["In-Reply-To".to_owned(), "Message-ID".to_owned()];
    assert!(matches!(accepted(&names), Err(ControlError::Header(name)) if name == "Message-ID"));
}

#[test]
fn a_send_with_reply_and_custom_headers_is_accepted() {
    let names = ["References", "List-Unsubscribe", "X-Kiln"].map(str::to_owned);
    assert!(accepted(&names).is_ok());
}

#[test]
fn a_bare_message_id_gets_angle_brackets() {
    assert_eq!(
        bracketed("kiln-7@kilnworks.test"),
        "<kiln-7@kilnworks.test>"
    );
}

#[test]
fn a_bracketed_message_id_is_kept() {
    assert_eq!(
        bracketed("<kiln-7@kilnworks.test>"),
        "<kiln-7@kilnworks.test>"
    );
}

#[tokio::test]
async fn a_saved_attachment_is_found_by_its_message_and_number_in_any_folder() {
    let root = std::env::temp_dir().join(format!("metis-e2e-{}", uuid::Uuid::new_v4()));
    let folder = root.join("tmp/email/session-4/email-attachment");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("kiln-7@kilnworks.test-1.txt"), b"glaze").unwrap();
    std::fs::write(folder.join("kiln-7@kilnworks.test-2.bin"), b"slip").unwrap();
    let found = saved(&root, "kiln-7@kilnworks.test-2").await.unwrap();
    let absent = saved(&root, "kiln-7@kilnworks.test-3").await.unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!((found, absent), (Some(b"slip".to_vec()), None));
}
