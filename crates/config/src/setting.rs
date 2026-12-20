#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    #[error("{name} is not set")]
    Missing { name: &'static str },
    #[error("{name} cannot be read: {reason}")]
    Invalid { name: &'static str, reason: String },
}
