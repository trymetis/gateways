use super::{addresses, header, mailbox};

const RAW: &[u8] = b"From: \"Rivas, Ana\" <ana.rivas@kilnworks.test>\r\n\
To: Bo Tanaka <bo.tanaka@kilnworks.test>, \"Marchetti, Odile\" <odile@lanternworks.net>,\r\n\
\x20glaze@lanternworks.net\r\n\
Subject: Kiln\r\n\
\tschedule\r\n\
\r\n\
Subject: not a header\r\n";

#[test]
fn a_folded_header_is_read_as_one_value() {
    assert_eq!(header(RAW, "subject"), Some("Kiln\tschedule".to_owned()));
}

#[test]
fn a_list_splits_on_commas_outside_quotes_and_angles() {
    assert_eq!(
        addresses(&header(RAW, "To").unwrap()),
        vec![
            "bo.tanaka@kilnworks.test",
            "odile@lanternworks.net",
            "glaze@lanternworks.net"
        ]
    );
}

#[test]
fn a_quoted_display_name_is_unescaped() {
    assert_eq!(
        mailbox("\"Ana \\\"Kiln\\\" Rivas\" <ana.rivas@kilnworks.test>"),
        (
            Some("Ana \"Kiln\" Rivas".to_owned()),
            "ana.rivas@kilnworks.test".to_owned()
        )
    );
}

#[test]
fn a_bare_address_has_no_name() {
    assert_eq!(
        mailbox("  glaze@lanternworks.net "),
        (None, "glaze@lanternworks.net".to_owned())
    );
}
