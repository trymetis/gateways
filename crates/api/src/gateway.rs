use std::fmt;
use std::sync::Arc;

use metis_gateway_contract::account::Accounts;
use metis_gateway_contract::calendar::Calendar;
use metis_gateway_contract::change::ChangeLog;
use metis_gateway_contract::contacts::Contacts;
use metis_gateway_contract::drive::Drive;
use metis_gateway_contract::mail::Mail;
use metis_gateway_contract::meta::Resource;
use metis_gateway_contract::oauth::OAuthStore;
use metis_gateway_contract::platform::Platform;
use metis_gateway_contract::slug::Slugger;
use metis_gateway_contract::subscription::SubscriptionStore;

use crate::settings::Settings;

pub struct Gateway {
    pub settings: Settings,
    pub platform: Arc<dyn Platform>,
    pub slugger: Arc<dyn Slugger>,
    pub accounts: Arc<dyn Accounts>,
    pub oauth: Arc<dyn OAuthStore>,
    pub subscriptions: Arc<dyn SubscriptionStore>,
    pub changes: Arc<dyn ChangeLog>,
    pub mail: Option<Arc<dyn Mail>>,
    pub drive: Option<Arc<dyn Drive>>,
    pub calendar: Option<Arc<dyn Calendar>>,
    pub contacts: Option<Arc<dyn Contacts>>,
}

impl Gateway {
    #[must_use]
    pub fn resources(&self) -> Vec<Resource> {
        [
            (Resource::Mail, self.mail.is_some()),
            (Resource::Drive, self.drive.is_some()),
            (Resource::Calendar, self.calendar.is_some()),
            (Resource::Contacts, self.contacts.is_some()),
        ]
        .into_iter()
        .filter_map(|(resource, served)| served.then_some(resource))
        .collect()
    }

    #[must_use]
    pub fn serves(&self, resource: Resource) -> bool {
        self.resources().contains(&resource)
    }
}

impl fmt::Debug for Gateway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gateway")
            .field("settings", &self.settings)
            .field("resources", &self.resources())
            .finish_non_exhaustive()
    }
}
