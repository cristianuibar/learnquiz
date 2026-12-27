fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rustc-check-cfg=cfg(has_generation)");
    println!("cargo::rerun-if-changed=src/jobs");
    if std::path::Path::new("src/jobs/generation/mod.rs").is_file() {
        println!("cargo::rustc-cfg=has_generation");
    }
}
