use std::fmt::Write;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use axum_server::Handle;
use axum_server::tls_rustls::RustlsConfig;
use bytes::Bytes;
use metis_gateway_contract::backend::Chain;
use rcgen::CertifiedKey;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};

const HOST: &str = "api.github.com";
const DOWNLOAD: &str = "/release";

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("no certificate can be made")]
    Certificate(#[from] rcgen::Error),
    #[error("the release cannot be served")]
    Serve(#[from] io::Error),
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub bytes: Bytes,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub tag: String,
    pub asset: Option<Asset>,
}

#[derive(Debug)]
pub struct Local {
    pub proxy: String,
    pub certificate: PathBuf,
}

#[must_use]
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

async fn releases(State(release): State<Arc<Release>>) -> Json<Value> {
    let assets: Vec<Value> = release
        .asset
        .iter()
        .map(|asset| {
            json!({
                "name": asset.name,
                "browser_download_url": format!("https://{HOST}{DOWNLOAD}"),
                "digest": format!("sha256:{}", sha256(&asset.bytes)),
            })
        })
        .collect();
    Json(json!([{
        "tag_name": release.tag,
        "draft": false,
        "prerelease": false,
        "assets": assets,
    }]))
}

async fn download(State(release): State<Arc<Release>>) -> Bytes {
    let asset = release.asset.as_ref();
    asset.map_or_else(Bytes::new, |asset| asset.bytes.clone())
}

async fn tunnel(client: TcpStream, server: SocketAddr) -> io::Result<()> {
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

async fn proxy(listener: TcpListener, server: SocketAddr) {
    while let Ok((client, _)) = listener.accept().await {
        tokio::spawn(async move {
            if let Err(error) = tunnel(client, server).await {
                tracing::warn!(error = %Chain(&error), "a connection ended early");
            }
        });
    }
}

pub async fn start(release: Release, folder: &Path) -> Result<Local, LocalError> {
    let CertifiedKey { cert, signing_key } = rcgen::generate_simple_self_signed([HOST.to_owned()])?;
    let certificate = folder.join("github.crt");
    tokio::fs::write(&certificate, cert.pem()).await?;
    let config =
        RustlsConfig::from_pem(cert.pem().into(), signing_key.serialize_pem().into()).await?;
    let router = Router::new()
        .route("/repos/trymetis/gateways/releases", get(releases))
        .route(DOWNLOAD, get(download))
        .with_state(Arc::new(release));
    let handle = Handle::new();
    let server = tokio::spawn(
        axum_server::bind_rustls((Ipv4Addr::LOCALHOST, 0).into(), config)
            .handle(handle.clone())
            .serve(router.into_make_service()),
    );
    let Some(address) = handle.listening().await else {
        return Err(io::Error::other(format!("{:?}", server.await)).into());
    };
    let (listener, url) = super::listen().await?;
    tokio::spawn(proxy(listener, address));
    Ok(Local {
        proxy: url,
        certificate,
    })
}
