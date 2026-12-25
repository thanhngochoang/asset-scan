//! Gives the Windows program its icon and version.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/assetscan.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/assetscan.ico")
            .set("ProductName", "AssetScan")
            .set("FileDescription", "AssetScan - computer inventory")
            .compile()
            .expect("the resource compiler works");
    }
}
