//! Gives the Windows executable its icon. Only a Windows host has the resource compiler.

fn main() {
    println!("cargo:rerun-if-changed=packaging/runtion.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/runtion.ico");
        res.set("ProductName", "Runtion");
        res.set("FileDescription", "Runtion, a native Notion client");
        if let Err(e) = res.compile() {
            println!("cargo:warning=The Windows icon wasn't embedded: {e}");
        }
    }
}
