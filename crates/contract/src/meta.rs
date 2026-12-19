use strum::{EnumString, IntoStaticStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, IntoStaticStr, EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum Resource {
    Mail,
    Drive,
    Calendar,
    Contacts,
}

impl Resource {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}
