use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use metis_gateway_api::Gateway;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::mail::{Folder, Mail, MessageFile, MessageSummary, Placement};
use metis_gateway_contract::page::Limit;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::post::{Parcel, Post};
use crate::settings::with_defaults;
use crate::{TemporaryFolder, assemble};

pub const KILN: &[u8] = b"From: Ana Rivas <ana@kilnworks.test>\r\n\
To: odile@kilnworks.test\r\n\
Cc: tomas@lanternworks.net\r\n\
Bcc: ivo+glaze@kilnworks.test\r\n\
Date: Tue, 03 Mar 2026 09:30:00 +0000\r\n\
Message-ID: <kiln-7@kilnworks.test>\r\n\
Subject: Kiln schedule\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=glaze\r\n\
\r\n\
--glaze\r\n\
Content-Type: text/plain\r\n\
\r\n\
Firing starts at noon.\r\n\
--glaze\r\n\
Content-Type: text/csv\r\n\
Content-Disposition: attachment; filename=\"cones.csv\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
Y29uZSw2\r\n\
--glaze--\r\n";

pub struct TestGateway {
    pub gateway: Arc<Gateway>,
    pub post: Post,
    pub parcels: UnboundedReceiver<Parcel>,
    pub folder: TemporaryFolder,
}

impl TestGateway {
    pub async fn new() -> Self {
        let vars = HashMap::from([("GATEWAY_DOMAIN".to_owned(), "kilnworks.test".to_owned())]);
        let vars = with_defaults(vars, "127.0.0.1:8080".parse().unwrap()).unwrap();
        let folder = TemporaryFolder::new().unwrap();
        let (post, parcels) = Post::new();
        let (gateway, _) = assemble(&vars, &folder.0, post.clone()).await.unwrap();
        Self {
            gateway,
            post,
            parcels,
            folder,
        }
    }

    pub async fn account(&self, name: &str) -> AccountId {
        let name = name.parse().unwrap();
        let accounts = &self.gateway.accounts;
        accounts.create(name, None, None).await.unwrap().identity.id
    }

    pub fn mail(&self) -> &Arc<dyn Mail> {
        self.gateway.mail.as_ref().unwrap()
    }

    pub async fn send(&self, account: &AccountId, raw: &'static [u8]) {
        let copy = Placement {
            folder: Folder::Sent,
            read: true,
            starred: false,
            received_at: None,
            delivered_to: Vec::new(),
        };
        self.mail()
            .send(
                account,
                MessageFile::parse(Bytes::from_static(raw)).unwrap(),
                copy,
                None,
            )
            .await
            .unwrap();
    }

    pub async fn listed(&self, account: &AccountId, folder: Folder) -> Vec<MessageSummary> {
        self.mail()
            .list(account, folder, None, Limit::default())
            .await
            .unwrap()
            .items
    }
}
