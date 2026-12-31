// Project Name: vrsc-xproxy
// File: build.rs
// Author: Siptruk
// Change Log:
// - v1.2.2: Added -Wno-implicit-function-declaration for haraka_portable.c to fix GCC 14 build errors on GitHub Actions, keeping C and C++ compilation split to avoid C++ name mangling on C symbols.

fn main() {
    // 1. Compile pure C sources (haraka_portable.c) without C++ name mangling
    cc::Build::new()
        .include("vendor/verushash")
        .include("vendor/verushash/crypto")
        .file("vendor/verushash/crypto/haraka_portable.c")
        .flag_if_supported("-Wno-implicit-function-declaration")
        .flag_if_supported("-O3")
        .warnings(false)
        .compile("verushash_c");

    // 2. Compile C++ sources (verus_hash, clhash_portable, and ABI wrapper)
    cc::Build::new()
        .cpp(true)
        .include("vendor/verushash")
        .include("vendor/verushash/crypto")
        .file("vendor/verushash/crypto/verus_clhash_portable.cpp")
        .file("vendor/verushash/crypto/verus_hash.cpp")
        .file("vendor/verushash/wrapper.cpp")
        .flag_if_supported("-std=c++17")
        .flag_if_supported("-O3")
        .warnings(false)
        .compile("verushash");

    println!("cargo:rerun-if-changed=vendor/verushash");
}