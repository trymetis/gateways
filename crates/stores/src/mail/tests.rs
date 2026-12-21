use bytes::Bytes;
use metis_gateway_contract::mail::{MessageIdHeader, parse_mail};

use super::with_message_id;

const BUILT: &[u8] = b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@quillfeather.org>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n";

#[test]
fn a_provider_assigned_message_id_replaces_the_built_one() {
    let raw = Bytes::from_static(BUILT);
    let mail = parse_mail(&raw).unwrap();
    let assigned =
        MessageIdHeader::try_from("<0100018e-glaze@eu-west-1.amazonses.com>".to_owned()).unwrap();
    assert_eq!(
        with_message_id(&raw, &mail, &assigned),
        Bytes::from_static(
            b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <0100018e-glaze@eu-west-1.amazonses.com>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n"
        )
    );
}
