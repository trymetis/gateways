use std::time::Duration;

use jiff::Timestamp;
use metis_gateway_contract::drive::Transfer;
use reqwest::Client;
use serde_json::Value;

use super::check::{Failure, eventually};
use super::http::Api;
use super::receiver::Receiver;
use super::setup::World;
use super::view;
use crate::control::{self, Accepted, Event, EventKind, Features, Inbound, Sent};

#[derive(Debug, Clone)]
pub struct Control {
    client: Client,
    base: String,
    pub features: Features,
}

impl Control {
    pub async fn connect(client: Client, base: &str) -> Result<Self, Failure> {
        let base = base.trim_end_matches('/').to_owned();
        let features = client
            .get(format!("{base}{}", control::FEATURES))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| Failure::new(format!("the control API cannot be reached: {error}")))?
            .json()
            .await
            .map_err(|error| Failure::new(format!("the control features do not read: {error}")))?;
        Ok(Self {
            client,
            base,
            features,
        })
    }

    pub async fn sent(&self) -> Result<Vec<Sent>, Failure> {
        self.client
            .get(format!("{}{}", self.base, control::SENT))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| Failure::new(format!("the provider's sends cannot be read: {error}")))?
            .json()
            .await
            .map_err(|error| Failure::new(format!("the provider's sends do not read: {error}")))
    }

    pub async fn inbound(&self, inbound: &Inbound) -> Result<Accepted, Failure> {
        self.client
            .post(format!("{}{}", self.base, control::INBOUND))
            .json(inbound)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| Failure::new(format!("the provider did not deliver: {error}")))?
            .json()
            .await
            .map_err(|error| Failure::new(format!("the delivery answer does not read: {error}")))
    }

    pub async fn redeliver(&self, id: &str) -> Result<(), Failure> {
        self.client
            .post(format!("{}{}", self.base, control::redeliver_path(id)))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| Failure::new(format!("the provider did not redeliver: {error}")))?;
        Ok(())
    }

    pub async fn event(&self, id: &str, kind: EventKind) -> Result<(), Failure> {
        self.client
            .post(format!("{}{}", self.base, control::events_path(id)))
            .json(&Event { kind })
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| {
                Failure::new(format!("the provider did not report {kind:?}: {error}"))
            })?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Context {
    pub world: World,
    pub control: Option<Control>,
    pub receiver: Option<Receiver>,
    pub started: Timestamp,
    pub wait: Duration,
    pub transfer: Option<Transfer>,
}

impl Context {
    pub async fn message(&self, api: &Api, folder: &str, subject: &str) -> Result<Value, Failure> {
        let path = format!("/v2/mail/messages?folder={folder}&limit=100");
        let what = format!("{subject} in {folder}");
        eventually(&what, self.wait, || async {
            let listed = api
                .get(&path)
                .await?
                .expect(reqwest::StatusCode::OK)?
                .json()?;
            Ok(view::find(&view::items(&listed)?, "subject", subject).cloned())
        })
        .await
    }

    pub async fn count(&self, api: &Api, folder: &str, subject: &str) -> Result<usize, Failure> {
        let listed: Value = api
            .get(&format!("/v2/mail/messages?folder={folder}&limit=100"))
            .await?
            .expect(reqwest::StatusCode::OK)?
            .json()?;
        Ok(view::items(&listed)?
            .iter()
            .filter(|item| item.get("subject").and_then(Value::as_str) == Some(subject))
            .count())
    }
}
