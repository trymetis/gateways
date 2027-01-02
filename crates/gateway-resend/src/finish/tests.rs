use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::middleware::from_fn;
use axum::routing::post;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::*;

#[tokio::test]
async fn a_request_is_finished_though_its_caller_has_gone() {
    let (started, caller_gone, finished) = (
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
    );
    let steps = (started.clone(), caller_gone.clone(), finished.clone());
    let send = move || async move {
        steps.0.notify_one();
        steps.1.notified().await;
        steps.2.notify_one();
    };
    let router = Router::new()
        .route("/send", post(send))
        .layer(from_fn(finish));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await });

    let mut caller = TcpStream::connect(address).await.unwrap();
    caller
        .write_all(b"POST /send HTTP/1.1\r\nhost: kiln\r\ncontent-length: 0\r\n\r\n")
        .await
        .unwrap();
    started.notified().await;
    drop(caller);
    tokio::time::sleep(Duration::from_millis(200)).await;
    caller_gone.notify_one();
    tokio::time::timeout(Duration::from_secs(2), finished.notified())
        .await
        .unwrap();
}
