//! Embeds the app's icon (app/web/brand/ripple-workspace.ico, made by scripts/make-icon.mjs) in
//! ripple-workspace-native.exe on Windows, so Explorer and shortcuts show it. The window takes
//! it from src/icon.rs.

const ICON: &str = "../../../app/web/brand/ripple-workspace.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Ripple Workspace")
        .set("FileDescription", "Ripple Workspace (native UI)")
        .set("OriginalFilename", "ripple-workspace-native.exe")
        .set_icon(ICON);
    res.compile().expect("embedding the Windows resource");
}
