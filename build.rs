// Embed the old Ronova icon into the Windows executable.
fn main() {
    #[cfg(windows)]
    {
        use std::io::Write;
        let _ = std::fs::create_dir_all(std::env::var("OUT_DIR").unwrap());
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "Ronova - a private, local-only media center");
        res.set("ProductName", "Ronova");
        if let Err(e) = res.compile() {
            let _ = std::io::stderr().write(format!("winresource: {e}").as_bytes());
        }
    }
}
