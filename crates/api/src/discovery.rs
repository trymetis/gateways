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
pub struct Capabilities {
    pub domain: Domain,
    pub resources: Vec<Resource>,
}

#[utoipa::path(
    get,
    path = "/v2/capabilities",
    responses(
        (status = 200, description = "The domain and the resources served", body = Capabilities),
        (status = 403, description = "Not a client token", body = ErrorBody),
    ),
    security(("client" = [])),
    tag = "discovery"
)]
pub async fn capabilities(
    State(gateway): State<Arc<Gateway>>,
    _caller: ClientCaller,
) -> Result<Json<Capabilities>, ApiError> {
    Ok(Json(Capabilities {
        domain: gateway.settings.domain.clone(),
        resources: gateway.resources(),
    }))
}
