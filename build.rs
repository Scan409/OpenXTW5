use std::env;
use std::path::PathBuf;
use std::process::Command;

/// Embed the release chip DB so the app never starts without voltage data.
/// The DB is not in Git, so source-only checkouts build with an empty one.
fn embed_chip_db() {
    let src = "../data/mdb.yg";
    println!("cargo:rerun-if-changed={src}");
    let db = std::fs::read(src).unwrap_or_else(|_| {
        println!("cargo:warning=../data/mdb.yg not found; building without an embedded chip DB");
        Vec::new()
    });
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("mdb.yg");
    std::fs::write(out, db).expect("write embedded chip DB");
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    embed_chip_db();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "msvc" {
        let res_file = out_dir.join("app_icon.res");
        if let Ok(status) = Command::new("rc.exe")
            .args(["/nologo", "/I", "assets", "/fo", res_file.to_str().unwrap(), "assets/app.rc"])
            .status()
        {
            if status.success() {
                println!("cargo:rustc-link-arg={}", res_file.display());
                return;
            }
        }
        println!("cargo:warning=rc.exe not found; building without embedded Windows .exe icon");
    } else {
        let res_obj = out_dir.join("app_icon.o");
        for tool in ["x86_64-w64-mingw32-windres", "windres"] {
            if let Ok(status) = Command::new(tool)
                .args(["-I", "assets", "-i", "assets/app.rc", "-O", "coff", "-o", res_obj.to_str().unwrap()])
                .status()
            {
                if status.success() {
                    println!("cargo:rustc-link-arg={}", res_obj.display());
                    return;
                }
            }
        }
        println!("cargo:warning=windres not found; building without embedded Windows .exe icon");
    }
}
