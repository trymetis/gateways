use metis_gateway_contract::address::Mailbox;

pub fn mailbox_text(mailbox: &Mailbox) -> String {
    mailbox.name.as_ref().map_or_else(
        || mailbox.address.as_str().to_owned(),
        |name| format!("{} {}", name.as_str(), mailbox.address.as_str()),
    )
}

pub fn mailboxes_text(mailboxes: &[Mailbox]) -> String {
    mailboxes
        .iter()
        .map(mailbox_text)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn name<T: Into<&'static str>>(value: T) -> &'static str {
    value.into()
}
