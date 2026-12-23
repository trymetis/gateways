use std::error::Error;
use std::num::NonZeroUsize;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::BytesMut;
use deadpool_postgres::tokio_postgres::error::{DbError, SqlState};
use deadpool_postgres::tokio_postgres::types::{FromSql, IsNull, ToSql, Type, to_sql_checked};
use deadpool_postgres::tokio_postgres::{self, Config};
use deadpool_postgres::{Manager, ManagerConfig, Pool, PoolError, RecyclingMethod};
use metis_gateway_contract::backend::BackendError;
use metis_gateway_db::{Database, DatabaseError, Row, Statement, Statements, Value};
use metis_gateway_macros::DebugCustom;
use rustls::crypto::aws_lc_rs;
use rustls::{ClientConfig, RootCertStore};
use tokio_postgres_rustls::MakeRustlsConnect;

static STATEMENTS: Statements = metis_gateway_db::postgres::STATEMENTS;

type BoxError = Box<dyn Error + Sync + Send>;

#[derive(Debug, thiserror::Error)]
pub enum PostgresError {
    #[error("the database address cannot be read")]
    Url,
    #[error("no trusted root certificate could be loaded: {0}")]
    Roots(String),
    #[error("the TLS settings cannot be built")]
    Tls(#[source] rustls::Error),
    #[error("the connection pool cannot be built")]
    Pool(#[source] deadpool_postgres::BuildError),
    #[error("no connection could be taken from the pool")]
    Connection(#[source] PoolError),
    #[error("a {expected} value cannot be bound to a {found} parameter")]
    Bind {
        expected: &'static str,
        found: String,
    },
    #[error("a {0} column cannot be read")]
    Column(String),
    #[error(transparent)]
    Postgres(tokio_postgres::Error),
}

#[derive(Debug, Clone)]
pub struct PostgresDatabase {
    pool: Pool,
}

impl PostgresDatabase {
    pub fn connect(url: &str, connections: NonZeroUsize) -> Result<Self, PostgresError> {
        let config: Config = url.parse().map_err(|_| PostgresError::Url)?;
        let loaded = rustls_native_certs::load_native_certs();
        if loaded.certs.is_empty() && !loaded.errors.is_empty() {
            let reasons = loaded
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            return Err(PostgresError::Roots(reasons.join("; ")));
        }
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(loaded.certs);
        let tls = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(PostgresError::Tls)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let manager = Manager::from_config(
            config,
            MakeRustlsConnect::new(tls),
            ManagerConfig {
                recycling_method: RecyclingMethod::Fast,
            },
        );
        let pool = Pool::builder(manager)
            .max_size(connections.get())
            .build()
            .map_err(PostgresError::Pool)?;
        tracing::debug!(
            connections = connections.get(),
            "the connection pool was built"
        );
        Ok(Self { pool })
    }

    async fn client(&self) -> Result<deadpool_postgres::Client, DatabaseError> {
        let client = self
            .pool
            .get()
            .await
            .map_err(|error| failure(PostgresError::Connection(error)))?;
        let status = self.pool.status();
        tracing::debug!(
            open = status.size,
            idle = status.available,
            "a connection was taken"
        );
        Ok(client)
    }
}

#[async_trait]
impl Database for PostgresDatabase {
    fn statements(&self) -> &'static Statements {
        &STATEMENTS
    }

    async fn query(&self, statement: Statement) -> Result<Vec<Row>, DatabaseError> {
        let client = self.client().await?;
        let prepared = client
            .prepare_cached(&statement.sql)
            .await
            .map_err(database_error)?;
        let params = params(&statement.params);
        let found = client
            .query(&prepared, &references(&params))
            .await
            .map_err(database_error)?;
        found
            .iter()
            .map(|row| {
                (0..row.len())
                    .map(|index| row.try_get::<_, Cell>(index).map(|cell| cell.0))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Row::new)
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(database_error)
    }

    async fn execute(&self, statement: Statement) -> Result<u64, DatabaseError> {
        let client = self.client().await?;
        let prepared = client
            .prepare_cached(&statement.sql)
            .await
            .map_err(database_error)?;
        let params = params(&statement.params);
        client
            .execute(&prepared, &references(&params))
            .await
            .map_err(database_error)
    }

    async fn batch(&self, statements: Vec<Statement>) -> Result<Vec<u64>, DatabaseError> {
        let mut client = self.client().await?;
        let transaction = client.transaction().await.map_err(database_error)?;
        let mut counts = Vec::with_capacity(statements.len());
        for statement in &statements {
            let prepared = transaction
                .prepare_cached(&statement.sql)
                .await
                .map_err(database_error)?;
            let params = params(&statement.params);
            let count = transaction
                .execute(&prepared, &references(&params))
                .await
                .map_err(database_error)?;
            counts.push(count);
        }
        transaction.commit().await.map_err(database_error)?;
        Ok(counts)
    }
}

#[derive(DebugCustom)]
#[debug(name_only)]
struct Param<'a>(&'a Value);

fn params(values: &[Value]) -> Vec<Param<'_>> {
    values.iter().map(Param).collect()
}

fn references<'a>(params: &'a [Param<'a>]) -> Vec<&'a (dyn ToSql + Sync)> {
    params
        .iter()
        .map(|param| -> &(dyn ToSql + Sync) { param })
        .collect()
}

fn mismatch(expected: &'static str, ty: &Type) -> BoxError {
    Box::new(PostgresError::Bind {
        expected,
        found: ty.name().to_owned(),
    })
}

impl ToSql for Param<'_> {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxError> {
        match self.0 {
            Value::Null => Ok(IsNull::Yes),
            Value::Integer(value) => match *ty {
                Type::INT8 => value.to_sql(ty, out),
                Type::INT4 => i32::try_from(*value)?.to_sql(ty, out),
                Type::INT2 => i16::try_from(*value)?.to_sql(ty, out),
                Type::BOOL => (*value != 0).to_sql(ty, out),
                _ => Err(mismatch("an integer", ty)),
            },
            Value::Real(value) => match *ty {
                Type::FLOAT8 => value.to_sql(ty, out),
                _ => Err(mismatch("a real", ty)),
            },
            Value::Text(value) => match *ty {
                Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => {
                    value.as_str().to_sql(ty, out)
                }
                _ => Err(mismatch("a text", ty)),
            },
            Value::Blob(value) => match *ty {
                Type::BYTEA => value.as_slice().to_sql(ty, out),
                _ => Err(mismatch("a blob", ty)),
            },
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    to_sql_checked!();
}

struct Cell(Value);

impl<'a> FromSql<'a> for Cell {
    fn from_sql(ty: &Type, raw: &'a [u8]) -> Result<Self, BoxError> {
        let value = match *ty {
            Type::INT8 => Value::Integer(i64::from_sql(ty, raw)?),
            Type::INT4 => Value::Integer(i64::from(i32::from_sql(ty, raw)?)),
            Type::INT2 => Value::Integer(i64::from(i16::from_sql(ty, raw)?)),
            Type::BOOL => Value::Integer(i64::from(bool::from_sql(ty, raw)?)),
            Type::FLOAT8 => Value::Real(f64::from_sql(ty, raw)?),
            Type::FLOAT4 => Value::Real(f64::from(f32::from_sql(ty, raw)?)),
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME => {
                Value::Text(String::from_sql(ty, raw)?)
            }
            Type::BYTEA => Value::Blob(Vec::<u8>::from_sql(ty, raw)?),
            _ => return Err(Box::new(PostgresError::Column(ty.name().to_owned()))),
        };
        Ok(Self(value))
    }

    fn from_sql_null(_: &Type) -> Result<Self, BoxError> {
        Ok(Self(Value::Null))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

fn database_error(error: tokio_postgres::Error) -> DatabaseError {
    match error.code() {
        Some(code @ (&SqlState::UNIQUE_VIOLATION | &SqlState::FOREIGN_KEY_VIOLATION)) => {
            let constraint = error.as_db_error().and_then(DbError::constraint);
            tracing::debug!(
                code = code.code(),
                constraint,
                "a statement met a constraint"
            );
            if code == &SqlState::UNIQUE_VIOLATION {
                DatabaseError::Unique
            } else {
                DatabaseError::Reference
            }
        }
        Some(
            code @ (&SqlState::T_R_SERIALIZATION_FAILURE
            | &SqlState::T_R_DEADLOCK_DETECTED
            | &SqlState::LOCK_NOT_AVAILABLE),
        ) => {
            tracing::debug!(code = code.code(), "the database was busy");
            DatabaseError::Busy
        }
        _ => failure(PostgresError::Postgres(error)),
    }
}

fn failure(error: PostgresError) -> DatabaseError {
    DatabaseError::Backend(BackendError::new(error))
}

#[cfg(test)]
mod tests;
