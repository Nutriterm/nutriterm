fn main() {
    // Source, store and package-manager builds omit both values. Private
    // signing material must never be provided to a build worker.
    println!("cargo:rerun-if-env-changed=NUTRITERM_UPDATE_PUBLIC_KEY");
    println!("cargo:rerun-if-env-changed=NUTRITERM_UPDATE_CHANNEL");
    let key = std::env::var_os("NUTRITERM_UPDATE_PUBLIC_KEY");
    let channel = std::env::var_os("NUTRITERM_UPDATE_CHANNEL");
    if key.is_some() || channel.is_some() {
        let key = key.expect("Missing update public key");
        let key = key.to_str().unwrap_or_default();
        assert!(
            key.len() == 64
                && key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                && key.bytes().any(|b| b != b'0'),
            "Expected an Ed25519 public key in lowercase hex"
        );
        let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
        let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap();
        assert!(
            matches!(
                (
                    os.as_str(),
                    arch.as_str(),
                    channel.as_deref().and_then(|s| s.to_str())
                ),
                (
                    "linux",
                    "x86_64",
                    Some("linux-x64-package" | "linux-x64-portable")
                ) | ("macos", "aarch64", Some("macos-arm64"))
                    | ("windows", "x86_64", Some("windows-x64"))
            ),
            "Select the direct update channel for this target"
        );
    }
    tauri_build::build()
}
