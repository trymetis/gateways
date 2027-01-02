use proptest::prelude::*;

use super::*;

fn file(raw: &str) -> MessageFile {
    MessageFile::parse(Bytes::copy_from_slice(raw.as_bytes())).unwrap()
}

fn header(value: &str) -> MessageIdHeader {
    MessageIdHeader::try_from(value.to_owned()).unwrap()
}

#[test]
fn a_provider_assigned_message_id_replaces_the_built_one() {
    let built = file(
        "From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
         To: odile@lanternworks.net\r\n\
         Message-ID: <kiln-7@quillfeather.org>\r\n\
         Subject: Kiln schedule\r\n\
         \r\n\
         Firing starts at noon.\r\n",
    );
    let given = built.with_message_id(&header("<0100018e-glaze@eu-west-1.amazonses.com>"));
    assert_eq!(
        given.raw(),
        &Bytes::from_static(
            b"From: Ana Rivas <ana.rivas@quillfeather.org>\r\n\
To: odile@lanternworks.net\r\n\
Message-ID: <0100018e-glaze@eu-west-1.amazonses.com>\r\n\
Subject: Kiln schedule\r\n\
\r\n\
Firing starts at noon.\r\n"
        )
    );
}

#[test]
fn a_message_without_a_message_id_is_left_as_it_is() {
    let built = file("From: ana.rivas@quillfeather.org\r\nSubject: Kiln\r\n\r\nNoon.\r\n");
    assert_eq!(
        built
            .clone()
            .with_message_id(&header("<glaze-4@email.amazonses.com>")),
        built
    );
}

const AROUND: [&str; 7] = [
    "Subject: Kiln schedule",
    "To: odile@lanternworks.net",
    "References: <tile-1@lanternworks.net> <tile-2@lanternworks.net>",
    "In-Reply-To: <tile-2@lanternworks.net>",
    "X-Folded: cone six,\n and cone ten",
    "Bad Name: refused",
    "List-Unsubscribe: <https://lanternworks.net/leave>",
];

proptest! {
    #[test]
    fn a_message_given_a_message_id_reads_as_its_new_bytes_do(
        before in prop::sample::subsequence(AROUND.to_vec(), 0..=7),
        built in "[a-z0-9]{1,40}",
        assigned in "[a-z0-9]{1,80}",
        folded in any::<bool>(),
        unix in any::<bool>(),
        split in 0_usize..=7,
    ) {
        let (above, below) = before.split_at(split.min(before.len()));
        let gap = if folded { "\n " } else { " " };
        let id = format!("Message-ID:{gap}<{built}@quillfeather.org>");
        let mut lines = vec!["From: Ana Rivas <ana.rivas@quillfeather.org>"];
        lines.extend(above);
        lines.push(&id);
        lines.extend(below);
        let raw = format!(
            "{}\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=glaze\n\n\
             --glaze\nContent-Type: text/plain\n\nFiring starts at noon.\n\
             --glaze\nContent-Type: text/csv; name=\"cones.csv\"\n\
             Content-Disposition: attachment; filename=\"cones.csv\"\n\
             Content-Transfer-Encoding: base64\n\nY29uZSw2\n--glaze--\n",
            lines.join("\n"),
        );
        let raw = if unix { raw } else { raw.replace('\n', "\r\n") };
        let given = file(&raw).with_message_id(&header(&format!("<{assigned}@amazonses.com>")));
        prop_assert_eq!(&given, &MessageFile::parse(given.raw().clone()).unwrap());
    }
}
