use std::path::PathBuf;

use metis_gateway_api::ApiDoc;
use utoipa::OpenApi;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/openapi.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut json = ApiDoc::openapi().to_pretty_json()?;
    json.push('\n');
    std::fs::write(&path, json)?;
    Ok(())
}
