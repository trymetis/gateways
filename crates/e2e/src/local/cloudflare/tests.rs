use crate::control::Verdict;

use super::{bracketed, verified};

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
