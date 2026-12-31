use std::net::Ipv4Addr;

use jiff::SignedDuration;
use reqwest::{Client, Method};
use tokio::net::TcpListener;

use super::*;
use crate::TemporaryFolder;

struct Bench {
    blobs: LinkedBlobs,
    key: BlobKey,
    parts: PartsId,
    client: Client,
    _folder: TemporaryFolder,
}

impl Bench {
    async fn new() -> Self {
        let folder = TemporaryFolder::new().unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let blobs = LinkedBlobs::new(LocalBlobs::new(folder.0.clone()), &address);
        let router = router(blobs.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let account = "account-odile".to_owned().try_into().unwrap();
        let key = BlobKey::file(&account, "file-4");
        Self {
            parts: blobs.start_parts(&key).await.unwrap(),
            blobs,
            key,
            client: Client::new(),
            _folder: folder,
        }
    }

    fn part(&self, number: u32, seconds: i64) -> String {
        let now = Timestamp::now();
        let expires_at = now + SignedDuration::from_secs(seconds);
        self.blobs
            .presign_part(&self.key, &self.parts, number, expires_at, now)
            .unwrap()
    }

    async fn send(&self, method: Method, url: &str, body: &'static str) -> (u16, String) {
        let answer = self.client.request(method, url).body(body).send().await;
        let answer = answer.unwrap();
        (answer.status().as_u16(), answer.text().await.unwrap())
    }

    async fn finish(&self) {
        let sent = self
            .blobs
            .sent_parts(&self.key, &self.parts, Timestamp::now())
            .await
            .unwrap();
        let mut sent: Vec<CompletedPart> = sent.into_iter().map(|sent| sent.part).collect();
        sent.sort_by_key(|part| part.number);
        self.blobs
            .complete_parts(&self.key, &self.parts, &sent)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn parts_sent_to_their_links_make_the_file_its_own_link_answers() {
    let bench = Bench::new().await;
    for (number, body) in [(2, "schedule"), (1, "kiln ")] {
        let sent = bench.send(Method::PUT, &bench.part(number, 60), body).await;
        assert_eq!(sent.0, 200);
    }
    bench.finish().await;
    let now = Timestamp::now();
    let expires_at = now + SignedDuration::from_secs(60);
    let saved = Saved::new(
        &"Kiln plan.txt".parse().unwrap(),
        "text/plain".parse().unwrap(),
    );
    let link = bench
        .blobs
        .presign_get(&bench.key, &saved, expires_at, now)
        .unwrap();
    let file = bench.client.get(link).send().await.unwrap();
    let headers = ["content-disposition", "content-type"]
        .map(|name| file.headers()[name].to_str().unwrap().to_owned());
    assert_eq!(
        headers,
        [
            "attachment; filename=\"Kiln plan.txt\"; filename*=UTF-8''Kiln%20plan%2Etxt",
            "text/plain"
        ]
    );
    assert_eq!(file.text().await.unwrap(), "kiln schedule");
}

#[tokio::test]
async fn a_link_ends_with_its_time_and_with_its_upload() {
    let bench = Bench::new().await;
    let (live, late) = (bench.part(1, 60), bench.part(1, -1));
    let mut statuses = Vec::new();
    for link in [&late, &live] {
        statuses.push(bench.send(Method::PUT, link, "glaze").await.0);
    }
    bench.finish().await;
    statuses.push(bench.send(Method::PUT, &live, "slip").await.0);
    assert_eq!(statuses, [403, 200, 404]);
}

#[tokio::test]
async fn a_link_serves_only_the_request_it_was_made_for() {
    let bench = Bench::new().await;
    let link = bench.part(1, 60);
    let unknown = format!("{}/glaze", bench.blobs.address);
    let mut statuses = Vec::new();
    for link in [&link, &unknown] {
        statuses.push(bench.send(Method::GET, link, "").await.0);
    }
    assert_eq!(statuses, [403, 403]);
}

#[tokio::test]
async fn a_page_of_any_site_may_use_a_link() {
    let bench = Bench::new().await;
    let link = bench.part(1, 60);
    let mut origins = Vec::new();
    for method in [Method::OPTIONS, Method::PUT] {
        let answer = bench.client.request(method, &link).send().await.unwrap();
        origins.push(answer.headers()["access-control-allow-origin"].clone());
    }
    assert_eq!(origins, ["*", "*"]);
}
