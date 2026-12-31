//! Links the icon, version and manifest when installer/build.sh has compiled them.
fn main() {
    println!("cargo:rerun-if-env-changed=SCALE_RESOURCES");
    if let Ok(path) = std::env::var("SCALE_RESOURCES") {
        println!("cargo:rerun-if-changed={path}");
        println!("cargo:rustc-link-arg-bins={path}");
    }
}
