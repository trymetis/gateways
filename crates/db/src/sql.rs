use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, OnceLock};

use metis_gateway_contract::account::AccountsError;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_contract::calendar::CalendarError;
use metis_gateway_contract::change::ChangeLogError;
use metis_gateway_contract::contacts::ContactsError;
use metis_gateway_contract::drive::DriveError;
use metis_gateway_contract::mail::MailError;
use metis_gateway_contract::oauth::OAuthStoreError;
use metis_gateway_contract::search::SearchError;
use metis_gateway_contract::subscription::SubscriptionError;

use crate::accounts::SqlAccounts;
use crate::calendar::SqlCalendar;
use crate::changes::SqlChangeLog;
use crate::contacts::SqlContacts;
use crate::database::{Database, DatabaseError, Row, Statement, Value};
use crate::drive::SqlDrive;
use crate::mail::SqlMail;
use crate::oauth::SqlOAuth;
use crate::statements::Statements;
use crate::subscriptions::SqlSubscriptions;

#[derive(Clone)]
pub struct Sql {
    db: Arc<dyn Database>,
    pub(crate) ready: Arc<OnceLock<()>>,
}

impl fmt::Debug for Sql {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sql")
            .field("ready", &self.ready.get().is_some())
            .finish_non_exhaustive()
    }
}

impl Sql {
    #[must_use]
    pub fn new(db: Arc<dyn Database>) -> Self {
        Self {
            db,
            ready: Arc::new(OnceLock::new()),
        }
    }

    pub(crate) fn statements(&self) -> &'static Statements {
        self.db.statements()
    }

    pub(crate) async fn query(
        &self,
        sql: &'static str,
        params: Vec<Value>,
    ) -> Result<Vec<Row>, DatabaseError> {
        self.query_statement(Statement::new(sql, params)).await
    }

    pub(crate) async fn query_statement(
        &self,
        statement: Statement,
    ) -> Result<Vec<Row>, DatabaseError> {
        let sql = statement.sql.clone();
        let params = statement.params.len();
        match self.db.query(statement).await {
            Ok(rows) => {
                tracing::debug!(sql = %Compact(&sql), params, rows = rows.len(), "query");
                Ok(rows)
            }
            Err(error) => {
                tracing::debug!(sql = %Compact(&sql), params, error = %Chain(&error), "a query failed");
                Err(error)
            }
        }
    }

    pub(crate) async fn execute(
        &self,
        sql: &'static str,
        params: Vec<Value>,
    ) -> Result<u64, DatabaseError> {
        let count = params.len();
        match self.db.execute(Statement::new(sql, params)).await {
            Ok(changed) => {
                tracing::debug!(sql = %Compact(sql), params = count, changed, "statement");
                Ok(changed)
            }
            Err(error) => {
                tracing::debug!(sql = %Compact(sql), params = count, error = %Chain(&error), "a statement failed");
                Err(error)
            }
        }
    }

    pub(crate) async fn batch(
        &self,
        statements: Vec<Statement>,
    ) -> Result<Vec<u64>, DatabaseError> {
        let sql: Vec<Cow<'static, str>> = statements
            .iter()
            .map(|statement| statement.sql.clone())
            .collect();
        match self.db.batch(statements).await {
            Ok(changed) => {
                tracing::debug!(sql = %Batch(&sql), ?changed, "batch");
                Ok(changed)
            }
            Err(error) => {
                tracing::debug!(sql = %Batch(&sql), error = %Chain(&error), "a batch failed");
                Err(error)
            }
        }
    }

    #[must_use]
    pub const fn accounts(&self) -> SqlAccounts<'_> {
        SqlAccounts { sql: self }
    }

    #[must_use]
    pub const fn oauth(&self) -> SqlOAuth<'_> {
        SqlOAuth { sql: self }
    }

    #[must_use]
    pub const fn subscriptions(&self) -> SqlSubscriptions<'_> {
        SqlSubscriptions { sql: self }
    }

    #[must_use]
    pub const fn changes(&self) -> SqlChangeLog<'_> {
        SqlChangeLog { sql: self }
    }

    #[must_use]
    pub const fn mail(&self) -> SqlMail<'_> {
        SqlMail { sql: self }
    }

    #[must_use]
    pub const fn drive(&self) -> SqlDrive<'_> {
        SqlDrive { sql: self }
    }

    #[must_use]
    pub const fn calendar(&self) -> SqlCalendar<'_> {
        SqlCalendar { sql: self }
    }

    #[must_use]
    pub const fn contacts(&self) -> SqlContacts<'_> {
        SqlContacts { sql: self }
    }
}

struct Compact<'a>(&'a str);

impl fmt::Display for Compact<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, word) in self.0.split_whitespace().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            f.write_str(word)?;
        }
        Ok(())
    }
}

struct Batch<'a>(&'a [Cow<'static, str>]);

impl fmt::Display for Batch<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, sql) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            Compact(sql).fmt(f)?;
        }
        Ok(())
    }
}

pub fn backend(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> BackendError {
    BackendError::new(error)
}

pub fn one(changed: &[u64], index: usize) -> bool {
    changed.get(index).copied().unwrap_or(0) > 0
}

pub fn first(rows: Vec<Row>) -> Option<Row> {
    rows.into_iter().next()
}

pub fn json_list<T: AsRef<str>>(items: &[T]) -> String {
    serde_json::Value::Array(
        items
            .iter()
            .map(|item| serde_json::Value::String(item.as_ref().to_owned()))
            .collect(),
    )
    .to_string()
}

pub fn count(value: u64) -> Result<i64, DatabaseError> {
    i64::try_from(value).map_err(|_| DatabaseError::Stored("a size beyond the database's range"))
}

pub fn size(value: i64) -> Result<u64, DatabaseError> {
    u64::try_from(value).map_err(|_| DatabaseError::Stored("a negative size"))
}

impl From<DatabaseError> for AccountsError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for OAuthStoreError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for SubscriptionError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for ChangeLogError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for MailError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for DriveError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for CalendarError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

impl From<DatabaseError> for ContactsError {
    fn from(error: DatabaseError) -> Self {
        Self::Backend(backend(error))
    }
}

pub fn search_failed(error: SearchError) -> BackendError {
    backend(error)
}
