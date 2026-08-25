fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");

    // Link against Npcap SDK (WinPcap-compatible) when building on Windows.
    #[cfg(target_os = "windows")]
    {
        let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let sdk_lib = manifest_dir
            .join("..")
            .join("tools")
            .join("npcap-sdk")
            .join("Lib")
            .join("x64");
        if sdk_lib.is_dir() {
            println!("cargo:rustc-link-search=native={}", sdk_lib.display());
            println!("cargo:rerun-if-changed={}", sdk_lib.join("wpcap.lib").display());
        } else {
            println!(
                "cargo:warning=Npcap SDK not found at {}; download npcap-sdk into tools/npcap-sdk (see scripts/fetch-npcap-sdk.mjs)",
                sdk_lib.display()
            );
        }
    }

    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!("windows-app-manifest.xml"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri build script");
}
