//! `-ObjC`: see `crates/media/build.rs`. The rest puts `Info.plist` into the
//! program, where macOS finds the reasons for microphone and camera.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=Info.plist");
    if std::env::var("CARGO_CFG_TARGET_VENDOR").is_ok_and(|it| it == "apple") {
        println!("cargo::rustc-link-arg=-ObjC");
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        println!(
            "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{folder}/Info.plist"
        );
    }
}
