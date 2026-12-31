use super::*;

const SHIPPED: &str = include_str!("../../../../gateway-cloudflare/wrangler.toml");

#[test]
fn the_shipped_configuration_is_run_from_elsewhere_with_keys_for_its_bucket() {
    let written = configured(SHIPPED, Path::new("/kiln/worker")).unwrap();
    let [mut shipped, mut written]: [Table; 2] =
        [SHIPPED, &written].map(|text| text.parse().unwrap());
    let bucket = section(&mut written, "r2_buckets").unwrap();
    assert_eq!(bucket["bucket_name"].as_str(), Some(BUCKET));
    let local = bucket.remove("local_dev").unwrap();
    assert_eq!(
        local["experimental_s3_credentials"],
        Value::Table(toml! {
            accessKeyId = "kiln-access"
            secretAccessKey = "kiln-secret"
        })
    );
    let cwd = section(&mut written, "build").unwrap().remove("cwd");
    assert_eq!(cwd, Some(Value::from("/kiln/worker")));
    assert_eq!(
        written.remove("main"),
        Some(Value::from("/kiln/worker/build/index.js"))
    );
    shipped.remove("main");
    assert_eq!(written, shipped);
}
