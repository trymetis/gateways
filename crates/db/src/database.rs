use std::any::type_name;
use std::borrow::Cow;
use std::str::FromStr;

use async_trait::async_trait;
use jiff::Timestamp;
use metis_gateway_contract::account::CredentialStamp;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_contract::oauth::TokenHash;
use serde::de::DeserializeOwned;

use crate::statements::Statements;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Integer(i64::from(value))
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Integer(i64::from(value))
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<Vec<u8>> for Value {
    fn from(value: Vec<u8>) -> Self {
        Self::Blob(value)
    }
}

impl From<Timestamp> for Value {
    fn from(value: Timestamp) -> Self {
        Self::Integer(value.as_microsecond())
    }
}

impl From<&TokenHash> for Value {
    fn from(value: &TokenHash) -> Self {
        Self::Blob(value.bytes().to_vec())
    }
}

impl From<&CredentialStamp> for Value {
    fn from(value: &CredentialStamp) -> Self {
        Self::Blob(value.bytes().to_vec())
    }
}

impl<T: Into<Self>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub sql: Cow<'static, str>,
    pub params: Vec<Value>,
}

impl Statement {
    #[must_use]
    pub const fn new(sql: &'static str, params: Vec<Value>) -> Self {
        Self {
            sql: Cow::Borrowed(sql),
            params,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("a row conflicts with a unique key")]
    Unique,
    #[error("a row names one that does not exist, or is still named by another")]
    Reference,
    #[error("the database is busy with another writer")]
    Busy,
    #[error("column {index} does not hold {expected}")]
    Column {
        index: usize,
        expected: &'static str,
    },
    #[error("the database holds {0} that cannot be read")]
    Stored(&'static str),
    #[error("a value cannot be written as JSON")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Backend(#[from] BackendError),
}

impl DatabaseError {
    #[must_use]
    pub fn from_sqlite_text(text: &str) -> Option<Self> {
        if text.contains("UNIQUE constraint failed") {
            Some(Self::Unique)
        } else if text.contains("FOREIGN KEY constraint failed") {
            Some(Self::Reference)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row(Vec<Value>);

impl Row {
    #[must_use]
    pub const fn new(values: Vec<Value>) -> Self {
        Self(values)
    }

    #[must_use]
    pub fn values(&self) -> &[Value] {
        &self.0
    }

    fn value(&self, index: usize) -> &Value {
        self.0.get(index).unwrap_or(&Value::Null)
    }

    pub fn integer(&self, index: usize) -> Result<i64, DatabaseError> {
        match self.value(index) {
            Value::Integer(value) => Ok(*value),
            _ => Err(DatabaseError::Column {
                index,
                expected: "an integer",
            }),
        }
    }

    pub fn optional_integer(&self, index: usize) -> Result<Option<i64>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.integer(index).map(Some),
        }
    }

    fn borrowed(&self, index: usize) -> Result<&str, DatabaseError> {
        match self.value(index) {
            Value::Text(value) => Ok(value),
            _ => Err(DatabaseError::Column {
                index,
                expected: "text",
            }),
        }
    }

    pub fn text(&self, index: usize) -> Result<String, DatabaseError> {
        self.borrowed(index).map(str::to_owned)
    }

    pub fn optional_text(&self, index: usize) -> Result<Option<String>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.text(index).map(Some),
        }
    }

    pub fn parsed<T: FromStr>(&self, index: usize) -> Result<T, DatabaseError> {
        self.borrowed(index)?
            .parse()
            .map_err(|_| DatabaseError::Column {
                index,
                expected: type_name::<T>(),
            })
    }

    pub fn optional_parsed<T: FromStr>(&self, index: usize) -> Result<Option<T>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.parsed(index).map(Some),
        }
    }

    pub fn json<T: DeserializeOwned>(&self, index: usize) -> Result<T, DatabaseError> {
        serde_json::from_str(self.borrowed(index)?).map_err(|_| DatabaseError::Column {
            index,
            expected: type_name::<T>(),
        })
    }

    pub fn optional_json<T: DeserializeOwned>(
        &self,
        index: usize,
    ) -> Result<Option<T>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.json(index).map(Some),
        }
    }

    pub fn blob(&self, index: usize) -> Result<Vec<u8>, DatabaseError> {
        match self.value(index) {
            Value::Blob(value) => Ok(value.clone()),
            _ => Err(DatabaseError::Column {
                index,
                expected: "a blob",
            }),
        }
    }

    pub fn optional_blob(&self, index: usize) -> Result<Option<Vec<u8>>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.blob(index).map(Some),
        }
    }

    pub fn boolean(&self, index: usize) -> Result<bool, DatabaseError> {
        self.integer(index).map(|value| value != 0)
    }

    pub fn timestamp(&self, index: usize) -> Result<Timestamp, DatabaseError> {
        Timestamp::from_microsecond(self.integer(index)?).map_err(|_| DatabaseError::Column {
            index,
            expected: "a time",
        })
    }

    pub fn optional_timestamp(&self, index: usize) -> Result<Option<Timestamp>, DatabaseError> {
        match self.value(index) {
            Value::Null => Ok(None),
            _ => self.timestamp(index).map(Some),
        }
    }
}

#[async_trait]
pub trait Database: Send + Sync {
    fn statements(&self) -> &'static Statements;
    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError>;
    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError>;
    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError>;
}

#[cfg(test)]
mod tests;
