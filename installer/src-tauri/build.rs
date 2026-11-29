fn main() {
    println!("cargo:rerun-if-changed=../../package.json");
    let pkg = std::fs::read_to_string("../../package.json").unwrap_or_default();
    let ver = pkg
        .lines()
        .find(|l| l.contains("\"version\""))
        .and_then(|l| l.split('"').nth(3))
        .unwrap_or("1.0.0");
    println!("cargo:rustc-env=SADA_APP_VERSION={ver}");
    tauri_build::build();
}
