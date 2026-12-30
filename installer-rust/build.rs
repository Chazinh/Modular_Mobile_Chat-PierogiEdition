use flate2::Compression;
use flate2::write::GzEncoder;
use std::io::Cursor;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=MC_INSTALLER_PAYLOAD");
    println!("cargo:rerun-if-changed=../assets/pierogi.ico");
    println!("cargo:rerun-if-changed=../client/public/icons/pierogi-dark-tile-192.png");
    println!("cargo:rerun-if-changed=src/ui/index.html");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let dest_payload = out_dir.join("payload.tar.gz");

    if let Ok(payload_path) = std::env::var("MC_INSTALLER_PAYLOAD")
        && !payload_path.trim().is_empty()
    {
        let src = PathBuf::from(payload_path.trim());
        println!("cargo:rerun-if-changed={}", src.display());
        if !src.is_file() {
            panic!("MC_INSTALLER_PAYLOAD file not found: {}", src.display());
        }
        std::fs::copy(&src, &dest_payload).expect("copy MC_INSTALLER_PAYLOAD into OUT_DIR");
    } else {
        // Standalone test/dev fixture payload so `cargo test` always works without pre-packaging.
        build_fixture_payload(&dest_payload);
    }

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "ModularChat 5.0.2 Setup");
        res.set("FileDescription", "ModularChat 5.0.2 — Native Rust Windows Installer");
        res.set("CompanyName", "ModularChat (Pierogi Edition)");
        res.set("LegalCopyright", "ModularChat Contributors");
        res.set("ProductVersion", "5.0.2.0");
        res.set("FileVersion", "5.0.2.0");

        let ico = Path::new("../assets/pierogi.ico");
        if ico.is_file() {
            res.set_icon(ico.to_str().expect("valid utf8 ico path"));
        }
        if let Err(err) = res.compile() {
            println!("cargo:warning=winresource compile skipped: {err}");
        }
    }
}

fn build_fixture_payload(dest: &Path) {
    let file = std::fs::File::create(dest).expect("create fixture payload.tar.gz");
    let gz = GzEncoder::new(file, Compression::fast());
    let mut builder = tar::Builder::new(gz);

    let files: &[(&str, &[u8])] = &[
        ("ModularChat.exe", b"FIXTURE_LAUNCHER_EXE"),
        ("modularchat-server.exe", b"FIXTURE_SERVER_EXE"),
        ("client-dist/index.html", b"<!doctype html><title>ModularChat 5.0.2</title>"),
        ("providers.example.json", b"{\"default\":\"9router\",\"providers\":[]}\n"),
        (".env.example", b"# ModularChat example env\nPORT=3000\n"),
        ("assets/pierogi.ico", b"FIXTURE_ICO"),
    ];

    for (rel, data) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, rel, Cursor::new(*data))
            .expect("append fixture entry");
    }

    let gz = builder.into_inner().expect("finish tar");
    gz.finish().expect("finish gzip");
}
