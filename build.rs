use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/dfo.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/dfo.ico")
            .set("ProductName", "DFO")
            .set("FileDescription", "DFO")
            .compile()
            .expect("Cannot embed DFO icon");
    }
    println!("cargo:rerun-if-env-changed=DFO_RELEASE_KEYS");
    let keys = env::var_os("DFO_RELEASE_KEYS")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(".key"));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, size) in [("signing.pub", 72), ("content.id", 32), ("content.key", 32)] {
        let path = keys.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path)
            .unwrap_or_else(|err| panic!("Cannot read DFO release key {}: {err}", path.display()));
        assert_eq!(bytes.len(), size, "Invalid DFO release key length: {name}");
        fs::write(out.join(name), bytes).unwrap();
    }
}
