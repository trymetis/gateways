#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Resource {
    Mail,
    Drive,
    Calendar,
    Contacts,
}

impl Resource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Drive => "drive",
            Self::Calendar => "calendar",
            Self::Contacts => "contacts",
        }
    }
}
