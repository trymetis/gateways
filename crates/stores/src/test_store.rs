use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use metis_gateway_blob::BlobStore;
use metis_gateway_blob_local::LocalBlobs;
use metis_gateway_contract::account::{AccountIdentity, CREDENTIAL_STAMP_BYTES, CredentialStamp};
use metis_gateway_contract::body::Body;
use metis_gateway_contract::id::AccountId;
use metis_gateway_contract::oauth::{Client, TokenHash};
use metis_gateway_contract::platform::{
    OutboundRequest, OutboundResponse, Platform, PlatformError, Task,
};
use metis_gateway_db::{
    Component, Database, DatabaseError, NewAccount, Row, Sql, Statement, Statements,
};
use metis_gateway_db_sqlite::SqliteDatabase;

static OPENED: AtomicU64 = AtomicU64::new(0);

pub const NOW: &str = "2026-03-04T12:00:00Z";

#[derive(Debug, Default)]
pub struct FixedPlatform {
    drawn: AtomicU64,
}

#[async_trait]
impl Platform for FixedPlatform {
    fn now(&self) -> Timestamp {
        NOW.parse().unwrap()
    }

    fn fill_random(&self, buffer: &mut [u8]) -> Result<(), PlatformError> {
        let mut state = self.drawn.fetch_add(1, Ordering::Relaxed);
        for byte in buffer {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *byte = state.to_be_bytes()[0];
        }
        Ok(())
    }

    async fn post(&self, _: OutboundRequest) -> Result<OutboundResponse, PlatformError> {
        Err(PlatformError::Timeout)
    }

    fn defer(&self, _: Task) {}
}

pub struct TestStore {
    folder: PathBuf,
    pub database: Arc<SqliteDatabase>,
    pub sql: Sql,
    pub platform: Arc<FixedPlatform>,
    pub blobs: Arc<dyn BlobStore>,
}

impl TestStore {
    pub async fn open() -> Self {
        let folder = std::env::temp_dir().join(format!(
            "metis-stores-{}-{}",
            std::process::id(),
            OPENED.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let database = Arc::new(
            SqliteDatabase::open(folder.join("gateway.db"), NonZeroUsize::new(2).unwrap()).unwrap(),
        );
        let sql = Sql::new(database.clone());
        sql.migrate(
            &[
                Component::Accounts,
                Component::OAuth,
                Component::Subscriptions,
                Component::Changes,
                Component::Mail,
                Component::Drive,
                Component::Calendar,
                Component::Contacts,
            ],
            NOW.parse().unwrap(),
        )
        .await
        .unwrap();
        for name in ["ana.rivas", "bo.tanaka"] {
            sql.accounts()
                .create(NewAccount {
                    identity: AccountIdentity {
                        id: id(&format!("account-{name}")),
                        name: id(name),
                        display_name: None,
                    },
                    password: None,
                    stamp: CredentialStamp::new([7; CREDENTIAL_STAMP_BYTES]),
                    created_at: NOW.parse().unwrap(),
                })
                .await
                .unwrap();
        }
        sql.oauth()
            .create_client(Client {
                id: id("client-metis"),
                name: id("Metis"),
                domain: None,
                redirect_uri: None,
                push: true,
                secret: TokenHash::new([9; 32]),
                created_at: NOW.parse().unwrap(),
            })
            .await
            .unwrap();
        Self {
            blobs: Arc::new(LocalBlobs::new(folder.join("blobs"))),
            platform: Arc::new(FixedPlatform::default()),
            folder,
            database,
            sql,
        }
    }

    pub async fn rows(&self, table: &str) -> i64 {
        let count = Statement {
            sql: format!("SELECT count(*) FROM {table}").into(),
            params: Vec::new(),
        };
        self.database.query(count).await.unwrap()[0]
            .integer(0)
            .unwrap()
    }

    pub fn files(&self) -> usize {
        let mut folders = vec![self.folder.join("blobs")];
        let mut files = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    files += 1;
                }
            }
        }
        files
    }

    pub fn interrupted(&self, sql: &str) -> Sql {
        let database = self.database.clone();
        let statement = Statement {
            sql: sql.to_owned().into(),
            params: Vec::new(),
        };
        self.interrupted_by(async move {
            database.execute(statement).await.unwrap();
        })
    }

    pub fn interrupted_by(&self, first: impl Future<Output = ()> + Send + 'static) -> Sql {
        Sql::new(Arc::new(Interrupted {
            database: self.database.clone(),
            first: Mutex::new(Some(Box::pin(first))),
        }))
    }

    pub fn full_disk(&self) -> Arc<dyn BlobStore> {
        let file = self.folder.join("full");
        std::fs::write(&file, b"no folder can be made in a file").unwrap();
        Arc::new(LocalBlobs::new(file))
    }
}

struct Interrupted {
    database: Arc<dyn Database>,
    first: Mutex<Option<BoxFuture<'static, ()>>>,
}

#[async_trait]
impl Database for Interrupted {
    fn statements(&self) -> &'static Statements {
        self.database.statements()
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        self.database.query(statement).await
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        self.database.execute(statement).await
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        let first = self.first.lock().unwrap().take();
        if let Some(first) = first {
            first.await;
        }
        self.database.batch(statements).await
    }
}

impl Drop for TestStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub fn id<T: std::str::FromStr<Err: std::fmt::Debug>>(value: &str) -> T {
    value.parse().unwrap()
}

pub fn account() -> AccountId {
    id("account-ana.rivas")
}

pub fn body(bytes: &'static [u8]) -> Body {
    Box::pin(futures_util::stream::iter([Ok(Bytes::from_static(bytes))]))
}
