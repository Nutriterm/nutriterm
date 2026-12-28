//! The Windows app could close without a word at its first HTTPS connection.
//! AWS-LC tests the processor's timing before it encrypts anything, and ends
//! the program when that fails. One in fourteen starts did on a busy computer.

#[test]
fn every_program_encrypts_with_ring() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for lock in [
        "Cargo.lock",
        "desktop/src-tauri/Cargo.lock",
        "web/Cargo.lock",
    ] {
        let text = std::fs::read_to_string(root.join(lock)).unwrap();
        let lock_file: toml::Table = text.parse().unwrap();
        let packages = lock_file["package"].as_array().unwrap();
        let has = |name: &str| packages.iter().any(|p| p["name"].as_str() == Some(name));
        assert!(has("rustls") && has("ring"), "{lock}");
        assert!(!has("aws-lc-rs") && !has("aws-lc-sys"), "{lock}");
    }
}
