//! WebRTC has Objective-C categories that the linker drops without `-ObjC`, and
//! the program ends with "unrecognized selector" as soon as one is used. Here it
//! reaches the tests of this crate from any folder and with any `RUSTFLAGS`,
//! which `.cargo/config.toml` would not. Every other package that links this one
//! into a program needs the same line, see `crates/app/build.rs`.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_VENDOR").is_ok_and(|it| it == "apple") {
        println!("cargo::rustc-link-arg=-ObjC");
    }
}
