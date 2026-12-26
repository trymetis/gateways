use super::api::Record;

const SENDERS: &str = "v=spf1";
const POLICY: &str = "v=dmarc1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Present,
    Absent,
    Clashing,
}

fn text(record: &Record) -> String {
    record
        .content
        .trim_matches('"')
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub fn standing(wanted: &Record, found: &[Record]) -> Standing {
    let content = text(wanted);
    let same_kind = |kind| {
        content.starts_with(kind) && found.iter().any(|record| text(record).starts_with(kind))
    };
    if same_kind(POLICY) || found.iter().any(|record| text(record) == content) {
        Standing::Present
    } else if same_kind(SENDERS) {
        Standing::Clashing
    } else {
        Standing::Absent
    }
}

#[cfg(test)]
mod tests;
