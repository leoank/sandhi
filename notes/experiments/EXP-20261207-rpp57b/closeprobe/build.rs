// Links the flake's libtailscale (ac7ed43), as crates/tailnet does.
fn main() {
    let dir = std::env::var("LIBTAILSCALE_LIB_DIR").expect("LIBTAILSCALE_LIB_DIR: build in the flake's dev shell");
    println!("cargo:rerun-if-env-changed=LIBTAILSCALE_LIB_DIR");
    println!("cargo:rustc-link-search=native={dir}");
    println!("cargo:rustc-link-lib=static=tailscale");
    if std::env::var("TARGET").unwrap_or_default().contains("apple") {
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Security");
    }
}
