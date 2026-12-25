fn main() {
    // `unrar_sys` references Registry and legacy CryptoAPI symbols from advapi32.lib on Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-lib=advapi32");
    }
}
