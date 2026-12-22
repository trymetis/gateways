use metis_gateway_blob::{BlobKey, BlobStore};
use metis_gateway_contract::backend::Chain;
use metis_gateway_contract::id::AccountId;

use super::{S3Blobs, S3Settings};

#[test]
fn an_unreachable_storage_names_its_cause_without_the_signed_address() {
    let blobs = S3Blobs::new(S3Settings {
        endpoint: "http://127.0.0.1:1".parse().unwrap(),
        region: "eu-kiln-1".to_owned(),
        bucket: "glaze-files".to_owned(),
        access_key: "kiln-access".to_owned(),
        secret: "kiln-secret".to_owned(),
        session_token: Some("kiln-session".to_owned()),
        path_style: true,
    })
    .unwrap();
    let account = AccountId::try_from("account-odile".to_owned()).unwrap();
    let error = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(blobs.get(&BlobKey::file(&account, "file-4")))
        .unwrap_err();
    let shown = Chain(&error).to_string();
    assert_eq!(
        (
            shown.starts_with("the storage cannot be reached: "),
            shown.to_ascii_lowercase().contains("connect"),
            shown.contains("X-Amz-Signature"),
            shown.contains("kiln-session"),
        ),
        (true, true, false, false),
        "{shown}"
    );
}
