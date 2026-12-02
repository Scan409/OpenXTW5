use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
        let res_obj = out_dir.join("app_icon.o");
        let status = Command::new("x86_64-w64-mingw32-windres")
            .args([
                "-I",
                "assets",
                "-i",
                "assets/app.rc",
                "-O",
                "coff",
                "-o",
                res_obj.to_str().unwrap(),
            ])
            .status()
            .expect("failed to run x86_64-w64-mingw32-windres");
        assert!(status.success(), "windres failed");
        println!("cargo:rustc-link-arg={}", res_obj.display());
    }
}
