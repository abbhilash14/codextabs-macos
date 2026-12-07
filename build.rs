use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=platform/window.m");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let objc = out.join("window.o");
    assert!(Command::new("xcrun")
        .args([
            "clang",
            "-fobjc-arc",
            "-Os",
            "-mmacosx-version-min=14.0",
            "-c",
            "platform/window.m",
            "-o"
        ])
        .arg(&objc)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ar")
        .arg("rcs")
        .arg(out.join("libwindow.a"))
        .arg(objc)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=window");
    for framework in ["AppKit", "Foundation", "WebKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
