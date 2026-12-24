fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(feature = "utoipa")]
    metis_gateway_utoipa_config::write();
}
