use std::time::Duration;

use async_trait::async_trait;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_db::{Database, DatabaseError, Row, Statement, Statements, Value};
use turso::transaction::TransactionBehavior;
use turso::{BatchResult, Builder, Connection, Error, Value as TursoValue};

static STATEMENTS: Statements = metis_gateway_db::turso::STATEMENTS;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum TursoError {
    #[error("the database file cannot be opened")]
    Open(#[source] Error),
    #[error(transparent)]
    Turso(Error),
}

#[derive(Debug, Clone)]
pub struct TursoDatabase {
    database: turso::Database,
}

impl TursoDatabase {
    pub async fn open(path: &str) -> Result<Self, TursoError> {
        let database = Builder::new_local(path)
            .experimental_index_method(true)
            .build()
            .await
            .map_err(TursoError::Open)?;
        tracing::debug!(path, "the database file was opened");
        Ok(Self { database })
    }

    async fn connection(&self) -> Result<Connection, DatabaseError> {
        let connection = self.database.connect().map_err(database_error)?;
        connection
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(database_error)?;
        connection
            .pragma_update("foreign_keys", "ON")
            .await
            .map_err(database_error)?;
        Ok(connection)
    }
}

#[async_trait]
impl Database for TursoDatabase {
    fn statements(&self) -> &'static Statements {
        &STATEMENTS
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        let connection = self.connection().await?;
        let mut found = connection
            .query(statement.sql.as_ref(), to_turso(statement.params))
            .await
            .map_err(database_error)?;
        let columns = found.column_count();
        let mut rows = Vec::new();
        while let Some(row) = found.next().await.map_err(database_error)? {
            let values = (0..columns)
                .map(|index| row.get_value(index).map(from_turso))
                .collect::<Result<Vec<_>, _>>()
                .map_err(database_error)?;
            rows.push(Row::new(values));
        }
        Ok(rows)
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        self.connection()
            .await?
            .execute(statement.sql.as_ref(), to_turso(statement.params))
            .await
            .map_err(database_error)
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        let steps = statements
            .into_iter()
            .map(|statement| (statement.sql.into_owned(), to_turso(statement.params)));
        let results = self
            .connection()
            .await?
            .transactional_batch(steps, TransactionBehavior::Immediate)
            .await
            .map_err(database_error)?;
        Ok(results.iter().map(BatchResult::rows_affected).collect())
    }
}

fn to_turso(params: Vec<Value>) -> Vec<TursoValue> {
    params
        .into_iter()
        .map(|value| match value {
            Value::Null => TursoValue::Null,
            Value::Integer(value) => TursoValue::Integer(value),
            Value::Real(value) => TursoValue::Real(value),
            Value::Text(value) => TursoValue::Text(value),
            Value::Blob(value) => TursoValue::Blob(value),
        })
        .collect()
}

fn from_turso(value: TursoValue) -> Value {
    match value {
        TursoValue::Null => Value::Null,
        TursoValue::Integer(value) => Value::Integer(value),
        TursoValue::Real(value) => Value::Real(value),
        TursoValue::Text(value) => Value::Text(value),
        TursoValue::Blob(value) => Value::Blob(value),
    }
}

fn database_error(error: Error) -> DatabaseError {
    match error {
        Error::BatchStatementFailed { error, .. } => database_error(*error),
        Error::Constraint(text) => {
            tracing::debug!(error = text, "a statement met a constraint");
            DatabaseError::from_sqlite_text(&text).unwrap_or_else(|| {
                DatabaseError::Backend(BackendError::new(TursoError::Turso(Error::Constraint(
                    text,
                ))))
            })
        }
        error @ (Error::Busy(_) | Error::BusySnapshot(_)) => {
            tracing::debug!(error = %Chain(&error), "the database was busy");
            DatabaseError::Busy
        }
        other => DatabaseError::Backend(BackendError::new(TursoError::Turso(other))),
    }
}
