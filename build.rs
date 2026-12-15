use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/assets/rust3d-icon.rc");
    println!("cargo:rerun-if-changed=src/assets/rust3d-icon.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let assets = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("src/assets");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let (artifact, success) = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let file = out.join("rust3d-icon.res");
        let ok = Command::new("rc.exe")
            .current_dir(&assets)
            .args(["/nologo", "/fo"])
            .arg(&file)
            .arg("rust3d-icon.rc")
            .status()
            .is_ok_and(|status| status.success());
        (file, ok)
    } else {
        let file = out.join("rust3d-icon.o");
        let compiler = env::var_os("WINDRES");
        let target = env::var("TARGET").unwrap();
        let prefixed = target.replace("-pc-windows-gnu", "-w64-mingw32") + "-windres";
        let ok = compiler.into_iter().chain([prefixed.into(), "windres".into()]).any(|tool| {
            Command::new(tool)
                .current_dir(&assets)
                .args(["--input", "rust3d-icon.rc", "--output-format", "coff", "--output"])
                .arg(&file)
                .status()
                .is_ok_and(|status| status.success())
        });
        (file, ok)
    };
    if success {
        println!("cargo:rustc-link-arg-bin=rust3d={}", artifact.display());
    } else {
        println!("cargo:warning=Windows resource compiler unavailable; Rust3D will still set its window icon at runtime.");
    }
}
