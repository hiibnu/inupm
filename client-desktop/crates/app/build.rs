//! `-ObjC`: see `crates/media/build.rs`. The rest puts `Info.plist` into the
//! program, where macOS finds the reasons for microphone and camera, and the icon
//! into the one for Windows.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=Info.plist");
    println!("cargo::rerun-if-changed=icon/icon.res");
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|it| it == "msvc") {
        println!("cargo::rustc-link-arg-bins={folder}/icon/icon.res");
    }
    if std::env::var("CARGO_CFG_TARGET_VENDOR").is_ok_and(|it| it == "apple") {
        println!("cargo::rustc-link-arg=-ObjC");
        println!(
            "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{folder}/Info.plist"
        );
    }
}
