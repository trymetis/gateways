use std::error::Error;
use std::fmt::Display;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use metis_gateway_contract::account::{AccountsError, AvatarError};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::calendar::CalendarError;
use metis_gateway_contract::change::ChangeLogError;
use metis_gateway_contract::contacts::ContactsError;
use metis_gateway_contract::drive::DriveError;
use metis_gateway_contract::mail::MailError;
use metis_gateway_contract::oauth::OAuthStoreError;
use metis_gateway_contract::platform::PlatformError;
use metis_gateway_contract::subscription::SubscriptionError;
use serde::Serialize;
use strum::IntoStaticStr;
use utoipa::ToSchema;

const UNAVAILABLE: &str = "The gateway's storage or mail provider cannot be reached.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, IntoStaticStr)]
#[cfg_attr(test, derive(strum::EnumIter))]
#[strum(serialize_all = "snake_case")]
pub enum ErrorCode {
    Invalid,
    Unauthorized,
    Forbidden,
    NotFound,
    AttachmentNotFound,
    UploadNotFound,
    NameTaken,
    Trashed,
    NotAFolder,
    FolderCycle,
    UploadIncomplete,
    PrimaryGroup,
    LinkExists,
    NotInvited,
    OtherOrganizer,
    NotDeleted,
    PreconditionFailed,
    TooLarge,
    AttachmentTooLarge,
    QuotaExceeded,
    Refused,
    Throttled,
    Internal,
    Unavailable,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: String,
    #[schema(examples(
        "invalid",
        "unauthorized",
        "forbidden",
        "not_found",
        "attachment_not_found",
        "upload_not_found",
        "name_taken",
        "trashed",
        "not_a_folder",
        "folder_cycle",
        "upload_incomplete",
        "primary_group",
        "link_exists",
        "not_invited",
        "other_organizer",
        "not_deleted",
        "precondition_failed",
        "too_large",
        "attachment_too_large",
        "quota_exceeded",
        "refused",
        "throttled",
        "internal",
        "unavailable"
    ))]
    pub code: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    message: String,
}

pub fn sentence(text: impl Display) -> String {
    let text = text.to_string();
    let mut chars = text.chars();
    let mut out: String = chars
        .next()
        .map_or_default(|first| first.to_uppercase().collect());
    out.push_str(chars.as_str());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

impl ApiError {
    fn new(status: StatusCode, code: ErrorCode, message: impl Display) -> Self {
        Self {
            status,
            code,
            message: sentence(message),
        }
    }

    pub fn bad_request(message: impl Display) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::Invalid, message)
    }

    pub fn invalid(field: &str, error: impl Display) -> Self {
        Self::bad_request(format!("{field}: {error}"))
    }

    pub fn unauthorized(message: impl Display) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized, message)
    }

    pub fn forbidden(message: impl Display) -> Self {
        Self::new(StatusCode::FORBIDDEN, ErrorCode::Forbidden, message)
    }

    pub fn not_found(message: impl Display) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, message)
    }

    pub fn conflict(code: ErrorCode, message: impl Display) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub fn precondition_failed(message: impl Display) -> Self {
        Self::new(
            StatusCode::PRECONDITION_FAILED,
            ErrorCode::PreconditionFailed,
            message,
        )
    }

    pub fn too_large(message: impl Display) -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLarge, message)
    }

    pub fn throttled(message: impl Display) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, ErrorCode::Throttled, message)
    }

    pub fn refused(message: impl Display) -> Self {
        Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::Refused,
            message,
        )
    }

    pub fn internal(message: impl Display) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            message,
        )
    }

    pub fn unavailable(error: &(dyn Error + 'static)) -> Self {
        tracing::error!(error = %Chain(error), "a store or service failed");
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            UNAVAILABLE,
        )
    }

    #[must_use]
    pub fn because(self, code: ErrorCode) -> Self {
        Self { code, ..self }
    }

    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status == StatusCode::UNPROCESSABLE_ENTITY {
            tracing::warn!(error = %self.message, "the mail provider refused a message");
        } else if self.status.is_client_error() {
            tracing::debug!(status = self.status.as_u16(), error = %self.message, "a request was refused");
        }
        (
            self.status,
            Json(ErrorBody {
                error: self.message,
                code: self.code.into(),
            }),
        )
            .into_response()
    }
}

impl From<PlatformError> for ApiError {
    fn from(error: PlatformError) -> Self {
        Self::unavailable(&error)
    }
}

impl From<AccountsError> for ApiError {
    fn from(error: AccountsError) -> Self {
        match error {
            AccountsError::NotFound | AccountsError::Deleted => Self::not_found(error),
            AccountsError::AlreadyExists => Self::conflict(ErrorCode::NameTaken, error),
            AccountsError::NotDeleted => Self::conflict(ErrorCode::NotDeleted, error),
            AccountsError::WrongPassword => Self::unauthorized(error),
            AccountsError::InvalidToken => Self::bad_request(error),
            AccountsError::Throttled { .. } => Self::throttled(error),
            AccountsError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<AvatarError> for ApiError {
    fn from(error: AvatarError) -> Self {
        match error {
            AvatarError::TooLarge => Self::too_large(error),
            other => Self::bad_request(other),
        }
    }
}

impl From<OAuthStoreError> for ApiError {
    fn from(error: OAuthStoreError) -> Self {
        match error {
            OAuthStoreError::ClientNotFound
            | OAuthStoreError::GrantNotFound
            | OAuthStoreError::AccountTokenNotFound => Self::not_found(error),
            OAuthStoreError::ClientExists => Self::conflict(ErrorCode::NameTaken, error),
            OAuthStoreError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<SubscriptionError> for ApiError {
    fn from(error: SubscriptionError) -> Self {
        match error {
            SubscriptionError::NotFound => Self::not_found(error),
            SubscriptionError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<ChangeLogError> for ApiError {
    fn from(error: ChangeLogError) -> Self {
        Self::unavailable(&error)
    }
}

impl From<MailError> for ApiError {
    fn from(error: MailError) -> Self {
        match error {
            MailError::NotFound => Self::not_found(error),
            MailError::AttachmentNotFound => {
                Self::not_found(error).because(ErrorCode::AttachmentNotFound)
            }
            MailError::UploadNotFound => Self::not_found(error).because(ErrorCode::UploadNotFound),
            MailError::UploadIncomplete => Self::conflict(ErrorCode::UploadIncomplete, error),
            MailError::AttachmentTooLarge => {
                Self::too_large(error).because(ErrorCode::AttachmentTooLarge)
            }
            MailError::Rejected(_) => Self::refused(error),
            MailError::Unparsed { .. } | MailError::PartSize { .. } => Self::bad_request(error),
            MailError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<DriveError> for ApiError {
    fn from(error: DriveError) -> Self {
        match error {
            DriveError::NotFound => Self::not_found(error),
            DriveError::UploadNotFound => Self::not_found(error).because(ErrorCode::UploadNotFound),
            DriveError::NameTaken => Self::conflict(ErrorCode::NameTaken, error),
            DriveError::Trashed => Self::conflict(ErrorCode::Trashed, error),
            DriveError::NotAFolder => Self::conflict(ErrorCode::NotAFolder, error),
            DriveError::Cycle => Self::conflict(ErrorCode::FolderCycle, error),
            DriveError::UploadIncomplete => Self::conflict(ErrorCode::UploadIncomplete, error),
            DriveError::QuotaExceeded => Self::too_large(error).because(ErrorCode::QuotaExceeded),
            DriveError::PartSize { .. } => Self::bad_request(error),
            DriveError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<CalendarError> for ApiError {
    fn from(error: CalendarError) -> Self {
        match error {
            CalendarError::GroupNotFound | CalendarError::NotFound | CalendarError::NoLink => {
                Self::not_found(error)
            }
            CalendarError::GroupTaken => Self::conflict(ErrorCode::NameTaken, error),
            CalendarError::PrimaryGroup => Self::conflict(ErrorCode::PrimaryGroup, error),
            CalendarError::LinkExists => Self::conflict(ErrorCode::LinkExists, error),
            CalendarError::NotInvited => Self::conflict(ErrorCode::NotInvited, error),
            CalendarError::Backend(_) => Self::unavailable(&error),
        }
    }
}

impl From<ContactsError> for ApiError {
    fn from(error: ContactsError) -> Self {
        match error {
            ContactsError::NotFound | ContactsError::GroupNotFound => Self::not_found(error),
            ContactsError::GroupNameTaken => Self::conflict(ErrorCode::NameTaken, error),
            ContactsError::EtagMismatch => Self::precondition_failed(error),
            ContactsError::Backend(_) => Self::unavailable(&error),
        }
    }
}

#[cfg(test)]
mod tests;
