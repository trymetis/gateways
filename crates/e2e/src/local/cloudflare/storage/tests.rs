use axum::routing::any;

use super::*;

async fn wrangler(headers: HeaderMap, uri: Uri, body: String) -> impl IntoResponse {
    let host = headers[HOST].to_str().unwrap();
    let ended = uri.query().is_some_and(|query| query.contains("ended"));
    let status = if ended {
        StatusCode::NOT_FOUND
    } else {
        StatusCode::OK
    };
    (
        status,
        [(ETAG, "\"glaze-7\"")],
        format!("{host} {uri} {body}"),
    )
}

#[tokio::test]
async fn requests_reach_wrangler_as_signed_and_the_parts_it_took_are_listed() {
    let (listener, worker_url) = crate::local::listen().await.unwrap();
    crate::local::serve(listener, Router::new().fallback(any(wrangler)));
    let storage = start(&worker_url).await.unwrap();
    let host = storage
        .trim_start_matches("http://")
        .trim_end_matches(S3_PATH);
    let http = Client::new();
    let object = format!("{storage}/glaze-files/drive/file%204");
    let part = |id: &str| format!("{object}?partNumber=2&uploadId={id}");
    let taken = http.put(part("open")).body("kiln").send().await.unwrap();
    assert_eq!(
        (
            taken.headers()[ETAG].to_str().unwrap().to_owned(),
            taken.text().await.unwrap()
        ),
        (
            "\"glaze-7\"".to_owned(),
            format!("{host} {S3_PATH}/glaze-files/drive/file%204?partNumber=2&uploadId=open kiln")
        )
    );
    http.put(part("ended")).body("kiln").send().await.unwrap();
    let mut listed = Vec::new();
    for id in ["open", "ended"] {
        let list = http.get(format!("{object}?uploadId={id}")).send().await;
        let list = list.unwrap().text().await.unwrap();
        listed.push(
            list.contains("<PartNumber>2</PartNumber>")
                && list.contains("<ETag>&quot;glaze-7&quot;</ETag><Size>4</Size>"),
        );
    }
    assert_eq!(listed, [true, false]);
}

#[tokio::test]
async fn a_download_answers_the_name_and_type_its_link_asks_for() {
    let (listener, worker_url) = crate::local::listen().await.unwrap();
    crate::local::serve(listener, Router::new().fallback(any(wrangler)));
    let storage = start(&worker_url).await.unwrap();
    let query = "response-content-disposition=attachment%3B%20filename%3Dkiln.csv\
                 &response-content-type=text%2Fcsv";
    let file = Client::new()
        .get(format!("{storage}/glaze-files/drive/file-4?{query}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        ["content-disposition", "content-type"].map(|name| file.headers()[name].to_str().unwrap()),
        ["attachment; filename=kiln.csv", "text/csv"]
    );
}
