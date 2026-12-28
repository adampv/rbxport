//! Compiles `ios/` into the iPad app, the way Tauri's plugins do it. Every other system gets an empty crate.

fn main() {
    println!("cargo:rerun-if-changed=ios");
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        // Xcode sets it to the iPad's SDK, but SwiftPM needs the Mac's to read Package.swift.
        std::env::remove_var("SDKROOT");
        let oldest = std::env::var("IPHONEOS_DEPLOYMENT_TARGET").unwrap_or_else(|_| "16.4".into());
        swift_rs::SwiftLinker::new("10.13").with_ios(&oldest).with_package("rbl-ipad", "ios").link();
    }
}
