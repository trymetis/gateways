use std::fmt::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use axum_server::Handle;
use axum_server::tls_rustls::RustlsConfig;
use bytes::Bytes;
use metis_gateway_contract::backend::Chain;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};

pub const HOST: &str = "api.github.com";
const DOWNLOAD: &str = "/release";

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("the release's file {0} cannot be read")]
    File(PathBuf, #[source] std::io::Error),
    #[error("the certificate cannot be read")]
    Certificate(#[source] std::io::Error),
    #[error("the release cannot be served")]
    Serve(#[source] std::io::Error),
    #[error("{0} cannot be bound")]
    Bind(SocketAddr, #[source] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub listen: SocketAddr,
    pub cert: PathBuf,
    pub key: PathBuf,
    pub tag: String,
    pub name: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone)]
struct Release {
    tag: Arc<str>,
    name: Arc<str>,
    file: Bytes,
}

async fn releases(State(release): State<Release>) -> Json<Value> {
    let digest = Sha256::digest(&release.file)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
    Json(json!([{
        "tag_name": &*release.tag,
        "draft": false,
        "prerelease": false,
        "assets": [{
            "name": &*release.name,
            "browser_download_url": format!("https://{HOST}{DOWNLOAD}"),
            "digest": format!("sha256:{digest}"),
        }],
    }]))
}

async fn download(State(release): State<Release>) -> Bytes {
    release.file
}

async fn tunnel(client: TcpStream, server: SocketAddr) -> std::io::Result<()> {
    let mut client = BufReader::new(client);
    let mut target = String::new();
    client.read_line(&mut target).await?;
    let mut header = String::new();
    while client.read_line(&mut header).await? > 2 {
        header.clear();
    }
    if !target.starts_with(&format!("CONNECT {HOST}:443 ")) {
        tracing::warn!(target = target.trim(), "only GitHub's API is served");
        return client.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
    }
    client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
    let mut server = TcpStream::connect(server).await?;
    copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

pub async fn run(settings: Settings) -> Result<(), LocalError> {
    let file = tokio::fs::read(&settings.file)
        .await
        .map_err(|error| LocalError::File(settings.file.clone(), error))?;
    let release = Release {
        tag: Arc::from(settings.tag),
        name: Arc::from(settings.name),
        file: Bytes::from(file),
    };
    let router = Router::new()
        .route("/repos/trymetis/gateways/releases", get(releases))
        .route(DOWNLOAD, get(download))
        .with_state(release);
    let certificate = RustlsConfig::from_pem_file(&settings.cert, &settings.key)
        .await
        .map_err(LocalError::Certificate)?;
    let handle = Handle::new();
    let server = axum_server::bind_rustls((Ipv4Addr::LOCALHOST, 0).into(), certificate)
        .handle(handle.clone())
        .serve(router.into_make_service());
    let server = tokio::spawn(server);
    let Some(address) = handle.listening().await else {
        return Err(LocalError::Serve(std::io::Error::other(format!(
            "{server:?}"
        ))));
    };
    let listener = TcpListener::bind(settings.listen)
        .await
        .map_err(|error| LocalError::Bind(settings.listen, error))?;
    tracing::info!(listen = %settings.listen, "the release is served as GitHub's");
    loop {
        let (client, _) = listener.accept().await.map_err(LocalError::Serve)?;
        tokio::spawn(async move {
            if let Err(error) = tunnel(client, address).await {
                tracing::warn!(error = %Chain(&error), "a connection ended early");
            }
        });
    }
}
