use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::routing::get;

use super::*;

type Left = Arc<Mutex<Vec<(&'static str, &'static str)>>>;

async fn list(State(left): State<Left>) -> String {
    let first = left.lock().unwrap().first().copied();
    let uploads = first.map_or_default(|(key, id)| {
        format!("<Upload><Key>{key}</Key><UploadId>{id}</UploadId></Upload>")
    });
    format!("<ListMultipartUploadsResult>{uploads}</ListMultipartUploadsResult>")
}

async fn cancel(
    State(left): State<Left>,
    Path(key): Path<String>,
    RawQuery(query): RawQuery,
) -> StatusCode {
    let query = query.unwrap();
    left.lock()
        .unwrap()
        .retain(|(kept, id)| *kept != key || !query.contains(&format!("uploadId={id}")));
    StatusCode::NO_CONTENT
}

#[tokio::test]
async fn every_unfinished_upload_is_cancelled_however_few_are_listed_at_once() {
    let left: Left = Arc::new(Mutex::new(vec![
        ("account-ana/mail/glaze", "upload-4"),
        ("account-bo/drive/cones", "upload-7"),
    ]));
    let router = Router::new()
        .route("/kiln", get(list))
        .route("/kiln/", get(list))
        .route("/kiln/{*key}", axum::routing::delete(cancel))
        .with_state(left.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    Uploads::of("kiln", &endpoint, "token-3", "lantern")
        .cancel()
        .await
        .unwrap();
    assert_eq!(*left.lock().unwrap(), []);
}
