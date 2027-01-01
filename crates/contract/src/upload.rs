use jiff::Timestamp;
use serde::Serialize;

use crate::id::UploadId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct PresignedPart {
    pub number: u32,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UploadTarget {
    #[serde(rename_all = "camelCase")]
    Parts {
        parts: Vec<PresignedPart>,
        expires_at: Timestamp,
    },
    #[serde(rename_all = "camelCase")]
    Relay { part_count: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub id: UploadId,
    pub part_size: u64,
    pub target: UploadTarget,
}
