use async_trait::async_trait;
use metis_gateway_contract::backend::{BackendError, Chain};
use metis_gateway_db::{Database, DatabaseError, Row, Statement, Statements, Value};
use turso_serverless::{
    BatchResult, Builder, Connection, Error, TransactionBehavior, Value as WireValue,
};

static STATEMENTS: Statements = metis_gateway_db::sqlite::STATEMENTS;

#[derive(Debug, thiserror::Error)]
pub enum LibsqlError {
    #[error("the database cannot be reached")]
    Connect(#[source] Error),
    #[error(transparent)]
    Libsql(Error),
}

#[derive(Debug, Clone)]
pub struct LibsqlDatabase {
    database: turso_serverless::Database,
}

impl LibsqlDatabase {
    pub async fn connect(url: String, token: Option<String>) -> Result<Self, LibsqlError> {
        let builder = Builder::new_remote(url);
        let builder = match token {
            Some(token) => builder.with_auth_token(token),
            None => builder,
        };
        let database = builder.build().await.map_err(LibsqlError::Connect)?;
        tracing::debug!("the remote database was opened");
        Ok(Self { database })
    }

    fn connection(&self) -> Result<Connection, DatabaseError> {
        self.database.connect().map_err(database_error)
    }
}

#[async_trait]
impl Database for LibsqlDatabase {
    fn statements(&self) -> &'static Statements {
        &STATEMENTS
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        let connection = self.connection()?;
        let mut found = connection
            .query(statement.sql.as_ref(), to_wire(statement.params))
            .await
            .map_err(database_error)?;
        let columns = found.column_count();
        let mut rows = Vec::new();
        while let Some(row) = found.next().await.map_err(database_error)? {
            let values = (0..columns)
                .map(|index| row.get_value(index).map(from_wire))
                .collect::<Result<Vec<_>, _>>()
                .map_err(database_error)?;
            rows.push(Row::new(values));
        }
        Ok(rows)
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        self.connection()?
            .execute(statement.sql.as_ref(), to_wire(statement.params))
            .await
            .map_err(database_error)
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        let steps = statements
            .into_iter()
            .map(|statement| (statement.sql.into_owned(), to_wire(statement.params)));
        let results = self
            .connection()?
            .transactional_batch(steps, TransactionBehavior::Immediate)
            .await
            .map_err(database_error)?;
        Ok(results.iter().map(BatchResult::rows_affected).collect())
    }
}

fn to_wire(params: Vec<Value>) -> Vec<WireValue> {
    params
        .into_iter()
        .map(|value| match value {
            Value::Null => WireValue::Null,
            Value::Integer(value) => WireValue::Integer(value),
            Value::Real(value) => WireValue::Real(value),
            Value::Text(value) => WireValue::Text(value),
            Value::Blob(value) => WireValue::Blob(value),
        })
        .collect()
}

fn from_wire(value: WireValue) -> Value {
    match value {
        WireValue::Null => Value::Null,
        WireValue::Integer(value) => Value::Integer(value),
        WireValue::Real(value) => Value::Real(value),
        WireValue::Text(value) => Value::Text(value),
        WireValue::Blob(value) => Value::Blob(value),
    }
}

fn database_error(error: Error) -> DatabaseError {
    match error {
        Error::BatchStatementFailed { error, .. } => database_error(*error),
        Error::Constraint(text) => {
            tracing::debug!(error = text, "a statement met a constraint");
            DatabaseError::from_sqlite_text(&text).unwrap_or_else(|| {
                DatabaseError::Backend(BackendError::new(LibsqlError::Libsql(Error::Constraint(
                    text,
                ))))
            })
        }
        error @ (Error::Busy(_) | Error::BusySnapshot(_)) => {
            tracing::debug!(error = %Chain(&error), "the database was busy");
            DatabaseError::Busy
        }
        other => DatabaseError::Backend(BackendError::new(LibsqlError::Libsql(other))),
    }
}
