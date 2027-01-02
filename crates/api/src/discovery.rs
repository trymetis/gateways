use std::num::NonZeroU16;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use metis_gateway_contract::address::Domain;
use metis_gateway_contract::meta::Resource;
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::ClientCaller;
use crate::error::{ApiError, ErrorBody};
use crate::gateway::Gateway;

#[derive(Debug, Serialize, ToSchema)]
pub struct Health {
    pub ok: bool,
}

#[utoipa::path(
    get,
    path = "/v2/health",
    responses((status = 200, description = "The gateway is up", body = Health)),
    tag = "discovery"
)]
pub async fn health() -> Json<Health> {
    Json(Health { ok: true })
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MailCapabilities {
    pub max_message_bytes: u64,
    #[schema(value_type = Option<u16>, minimum = 1, required)]
    pub empty_trash_days: Option<NonZeroU16>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DriveCapabilities {
    #[schema(value_type = Option<u16>, minimum = 1, required)]
    pub empty_trash_days: Option<NonZeroU16>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarCapabilities {}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContactsCapabilities {}

#[derive(Debug, Serialize, ToSchema)]
pub struct ResourceCapabilities {
    #[schema(required)]
    pub mail: Option<MailCapabilities>,
    #[schema(required)]
    pub drive: Option<DriveCapabilities>,
    #[schema(required)]
    pub calendar: Option<CalendarCapabilities>,
    #[schema(required)]
    pub contacts: Option<ContactsCapabilities>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Capabilities {
    pub domain: Domain,
    pub resources: ResourceCapabilities,
}

#[utoipa::path(
    get,
    path = "/v2/capabilities",
    responses(
        (status = 200, description = "The domain and what each resource offers, null for one that is not served; emptyTrashDays is null when nothing is deleted by itself, and maxMessageBytes counts attachments as they are sent, a third larger than their files", body = Capabilities),
        (status = 403, description = "Not a client token", body = ErrorBody),
    ),
    security(("client" = [])),
    tag = "discovery"
)]
pub async fn capabilities(
    State(gateway): State<Arc<Gateway>>,
    _caller: ClientCaller,
) -> Result<Json<Capabilities>, ApiError> {
    let days = gateway.settings.empty_trash_days;
    Ok(Json(Capabilities {
        domain: gateway.settings.domain.clone(),
        resources: ResourceCapabilities {
            mail: gateway.mail.as_ref().map(|mail| MailCapabilities {
                max_message_bytes: mail.largest_message(),
                empty_trash_days: days.mail,
            }),
            drive: gateway
                .serves(Resource::Drive)
                .then_some(DriveCapabilities {
                    empty_trash_days: days.drive,
                }),
            calendar: gateway
                .serves(Resource::Calendar)
                .then_some(CalendarCapabilities {}),
            contacts: gateway
                .serves(Resource::Contacts)
                .then_some(ContactsCapabilities {}),
        },
    }))
}
