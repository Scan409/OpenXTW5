use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");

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
