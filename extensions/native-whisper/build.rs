// Android (SPEC §18.1): whisper-rs-sys links the C++ runtime as `c++_shared`, which would add a `libc++_shared.so` dependency the
// app does not ship. Link the runtime statically instead: an empty `libc++_shared.a` earlier in the search path satisfies the
// `-lc++_shared` request, and `-static-libstdc++` makes clang link libc++ and libc++abi into the library.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let dir = PathBuf::from(env::var("OUT_DIR").unwrap()).join("stl");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("libc++_shared.a"), b"!<arch>\n").unwrap();
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-arg=-static-libstdc++");
    }
}
