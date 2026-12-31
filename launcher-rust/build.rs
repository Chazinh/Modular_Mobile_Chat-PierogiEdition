use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=../assets/pierogi.ico");
    println!("cargo:rerun-if-changed=../client/public/icons/pierogi-dark-tile-192.png");
    println!("cargo:rerun-if-changed=../client/public/icons/pierogi-light-tile-192.png");
    println!("cargo:rerun-if-changed=src/ui/index.html");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "ModularChat 5.0.6");
        res.set("FileDescription", "ModularChat 5.0.6 — Native Rust Server Manager");
        res.set("CompanyName", "ModularChat (Pierogi Edition)");
        res.set("LegalCopyright", "ModularChat Contributors");
        res.set("ProductVersion", "5.0.6.0");
        res.set("FileVersion", "5.0.6.0");

        let ico = Path::new("../assets/pierogi.ico");
        if ico.is_file() {
            res.set_icon(ico.to_str().expect("valid utf8 ico path"));
        }
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}
