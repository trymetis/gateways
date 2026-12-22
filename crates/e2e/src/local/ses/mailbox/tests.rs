use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::{Captured, Destination};

const RAW: &[u8] = b"From: Ana Rivas <ana.rivas@kilnworks.test>\r\n\
To: Bo Tanaka <bo.tanaka@kilnworks.test>\r\n\
Cc: glaze@lanternworks.net\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n";

fn captured(raw_data: String) -> Captured {
    Captured {
        id: "0100018e-kiln-7".to_owned(),
        source: "ana.rivas@kilnworks.test".to_owned(),
        raw_data: Some(raw_data),
        subject: None,
        destination: Destination::default(),
    }
}

#[test]
fn a_raw_send_takes_its_recipients_from_its_headers() {
    assert_eq!(
        captured(STANDARD.encode(RAW)).recipients(),
        vec!["bo.tanaka@kilnworks.test", "glaze@lanternworks.net"]
    );
}

#[test]
fn raw_data_that_is_not_base64_is_read_as_text() {
    let text = String::from_utf8(RAW.to_vec()).unwrap();
    assert_eq!(captured(text).raw().unwrap(), RAW);
}

#[test]
fn a_captured_send_carries_the_message_id_floci_stamps() {
    assert_eq!(
        captured(STANDARD.encode(RAW)).sent().message_id,
        Some("<0100018e-kiln-7@email.amazonses.com>".to_owned())
    );
}

#[test]
fn a_delivered_message_carries_only_the_message_id_ses_gives_it() {
    let raw = b"From: Ana Rivas <ana.rivas@kilnworks.test>\r\n\
Subject: Kiln schedule\r\n\
Message-ID:\r\n <kiln-7@kilnworks.test>\r\n\
\r\n\
Message-ID: a line of the body\r\n";
    assert_eq!(
        String::from_utf8(captured(STANDARD.encode(raw)).delivered().unwrap()).unwrap(),
        "Message-ID: <0100018e-kiln-7@email.amazonses.com>\r\n\
From: Ana Rivas <ana.rivas@kilnworks.test>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Message-ID: a line of the body\r\n"
    );
}
