use std::collections::HashMap;
use std::sync::Arc;

use metis_gateway_config::SettingError;
use metis_gateway_contract::backend::BackendError;
use metis_gateway_db::Database;

#[derive(Debug, thiserror::Error)]
pub enum DatabaseOpenError {
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error("the database cannot be opened")]
    Driver(#[source] BackendError),
}

fn driver(error: impl std::error::Error + Send + Sync + 'static) -> DatabaseOpenError {
    DatabaseOpenError::Driver(BackendError::new(error))
}

#[cfg(feature = "db-sqlite")]
mod db {
    use std::num::NonZeroUsize;
    use std::path::PathBuf;

    use metis_gateway_config::settings;
    use metis_gateway_db_sqlite::SqliteDatabase;

    use super::{Arc, Database, DatabaseOpenError, HashMap, driver};

    const READERS: NonZeroUsize = NonZeroUsize::new(4).unwrap();

    #[settings(prefix = "DATABASE_")]
    #[derive(Debug)]
    struct DatabaseSettings {
        #[setting(default = PathBuf::from("/mnt/data/gateway.db"))]
        path: PathBuf,
        #[setting(default = READERS)]
        readers: NonZeroUsize,
    }

    pub async fn open(
        vars: &HashMap<String, String>,
    ) -> Result<Arc<dyn Database>, DatabaseOpenError> {
        let settings = DatabaseSettings::from_vars(vars)?;
        let database = SqliteDatabase::open(&settings.path, settings.readers).map_err(driver)?;
        Ok(Arc::new(database))
    }
}

#[cfg(feature = "db-libsql")]
mod db {
    use metis_gateway_config::settings;
    use metis_gateway_db_libsql::LibsqlDatabase;

    use super::{Arc, Database, DatabaseOpenError, HashMap, driver};
    use metis_gateway_config::Secret;

    #[settings(prefix = "DATABASE_")]
    #[derive(Debug)]
    struct DatabaseSettings {
        url: String,
        token: Option<Secret>,
    }

    pub async fn open(
        vars: &HashMap<String, String>,
    ) -> Result<Arc<dyn Database>, DatabaseOpenError> {
        let settings = DatabaseSettings::from_vars(vars)?;
        let token = settings.token.map(|token| token.expose().to_owned());
        let database = LibsqlDatabase::connect(settings.url, token)
            .await
            .map_err(driver)?;
        Ok(Arc::new(database))
    }
}

#[cfg(feature = "db-turso")]
mod db {
    use metis_gateway_config::settings;
    use metis_gateway_db_turso::TursoDatabase;

    use super::{Arc, Database, DatabaseOpenError, HashMap, driver};

    #[settings(prefix = "DATABASE_")]
    #[derive(Debug)]
    struct DatabaseSettings {
        #[setting(default = String::from("/mnt/data/gateway.db"))]
        path: String,
    }

    pub async fn open(
        vars: &HashMap<String, String>,
    ) -> Result<Arc<dyn Database>, DatabaseOpenError> {
        let settings = DatabaseSettings::from_vars(vars)?;
        let database = TursoDatabase::open(&settings.path).await.map_err(driver)?;
        Ok(Arc::new(database))
    }
}

#[cfg(feature = "db-postgres")]
mod db {
    use std::num::NonZeroUsize;

    use metis_gateway_config::settings;
    use metis_gateway_db_postgres::PostgresDatabase;

    use super::{Arc, Database, DatabaseOpenError, HashMap, driver};
    use metis_gateway_config::Secret;

    const CONNECTIONS: NonZeroUsize = NonZeroUsize::new(8).unwrap();

    #[settings(prefix = "DATABASE_")]
    #[derive(Debug)]
    struct DatabaseSettings {
        url: Secret,
        #[setting(default = CONNECTIONS)]
        connections: NonZeroUsize,
    }

    pub async fn open(
        vars: &HashMap<String, String>,
    ) -> Result<Arc<dyn Database>, DatabaseOpenError> {
        let settings = DatabaseSettings::from_vars(vars)?;
        let database = PostgresDatabase::connect(settings.url.expose(), settings.connections)
            .map_err(driver)?;
        Ok(Arc::new(database))
    }
}

pub use db::open;
