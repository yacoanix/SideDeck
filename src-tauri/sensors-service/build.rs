fn main() {
    // Static imports are resolved from System32 only (no DLL planting next to the exe).
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
}
