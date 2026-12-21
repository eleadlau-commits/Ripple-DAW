//! Embeds the Windows version resource, the application manifest and the app's icon
//! (app/web/brand/ripple-workspace.ico, made by scripts/make-icon.mjs) into ripple-workspace.exe.
//! The icon is resource 1: Explorer, the Start menu and the installer's shortcuts show it, and
//! app.rs gives it to the windows (title bar and taskbar).

const ICON: &str = "../../../app/web/brand/ripple-workspace.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Ripple Workspace")
        .set("FileDescription", "Ripple Workspace")
        .set("CompanyName", "Ripple")
        .set("LegalCopyright", "Ripple")
        .set("OriginalFilename", "ripple-workspace.exe")
        .set("InternalName", "ripple-workspace")
        .set_icon(ICON)
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Ripple.Workspace" version="0.1.0.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
</assembly>"#,
        );
    res.compile().expect("embedding the Windows resource");
}
