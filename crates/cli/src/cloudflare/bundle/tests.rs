use std::io::Write;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::*;

const WRANGLER: &str = include_str!("../../../../gateway-cloudflare/wrangler.toml");

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn a_release_is_read_with_its_modules_and_settings() {
    let bundle = Bundle::read(&archive(&[
        ("build/index.js", b"glaze"),
        ("build/index_bg.wasm", b"slip"),
        ("build/snippets/worker-7/inline0.js", b"kiln"),
        ("build/package.json", b"{}"),
        ("wrangler.toml", WRANGLER.as_bytes()),
    ]))
    .unwrap();
    let module = |name: &str, media_type, bytes: &[u8]| Module {
        name: name.to_owned(),
        media_type,
        bytes: bytes.to_vec(),
    };
    assert_eq!(
        bundle,
        Bundle {
            main_module: "index.js".to_owned(),
            modules: vec![
                module("index.js", "application/javascript+module", b"glaze"),
                module("index_bg.wasm", "application/wasm", b"slip"),
                module(
                    "snippets/worker-7/inline0.js",
                    "application/javascript+module",
                    b"kiln"
                ),
            ],
            compatibility_date: "2026-12-01".to_owned(),
            database: "DB".to_owned(),
            bucket: "BLOBS".to_owned(),
            sender: "EMAIL".to_owned(),
            crons: vec!["0 3 * * *".to_owned()],
        }
    );
}

#[test]
fn a_release_without_its_main_module_is_refused() {
    let read = Bundle::read(&archive(&[("wrangler.toml", WRANGLER.as_bytes())]));
    assert!(matches!(read, Err(BundleError::Missing(main)) if main == "build/index.js"));
}
