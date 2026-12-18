fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo:rustc-link-arg-bin=tidalino=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=tidalino=/MANIFESTINPUT:{}",
            std::fs::canonicalize("app.manifest").unwrap().display()
        );
    } else {
        let file = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let obj = file.join("app.o");
        let rc = file.join("app.rc");
        std::fs::write(&rc, "1 24 \"app.manifest\"\n").unwrap();
        let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
        assert!(std::process::Command::new(tool)
            .args(["-O", "coff", "-i"])
            .arg(rc)
            .arg("-o")
            .arg(&obj)
            .status()
            .unwrap()
            .success());
        println!("cargo:rustc-link-arg-bin=tidalino={}", obj.display());
    }
}
