//! Embeds the Windows version resource and application manifest into ripple-host.exe.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "Ripple Workspace")
        .set("FileDescription", "Ripple Workspace engine host (ASIO)")
        .set("CompanyName", "Ripple")
        .set("LegalCopyright", "Ripple")
        .set("OriginalFilename", "ripple-host.exe")
        .set("InternalName", "ripple-host")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Ripple.Workspace.Host" version="0.1.0.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
</assembly>"#,
        );
    res.compile().expect("embedding the Windows resource");
}
