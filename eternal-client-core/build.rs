fn main() {
    // `mobile` covers what Android and iOS share: touch, the soft keyboard,
    // no self-update.
    println!("cargo::rustc-check-cfg=cfg(mobile)");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("android" | "ios")
    ) {
        println!("cargo:rustc-cfg=mobile");
    }

    // Where pyronyx's `loaded` feature is on (see Cargo.toml): Vulkan is
    // loaded at runtime rather than linked.
    println!("cargo::rustc-check-cfg=cfg(vulkan_loaded)");
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() != Ok("apple")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android")
    {
        println!("cargo:rustc-cfg=vulkan_loaded");
    }
}
