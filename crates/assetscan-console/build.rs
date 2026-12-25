//! Gives the Windows program its icon and version.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/console.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/console.ico")
            .set("ProductName", "AssetScan Console")
            .set(
                "FileDescription",
                "AssetScan Console - inventory of the network",
            )
            .compile()
            .expect("the resource compiler works");
    }
}
