pub mod cloudflare;
pub mod github;
mod mime;
pub mod resend;
pub mod ses;

use std::io;
use std::net::Ipv4Addr;

use axum::Router;
use metis_gateway_contract::backend::Chain;
use tokio::net::TcpListener;

async fn listen() -> io::Result<(TcpListener, String)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let url = format!("http://{}", listener.local_addr()?);
    Ok((listener, url))
}

fn serve(listener: TcpListener, router: Router) {
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            tracing::error!(error = %Chain(&error), "a local stopped");
        }
    });
}
