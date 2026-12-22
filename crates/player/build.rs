fn main() {
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    let dir = std::env::var("MPV_LIB_DIR").unwrap_or_else(|_| "/opt/homebrew/lib".to_owned());
    if std::path::Path::new(&dir).exists() {
        println!("cargo:rustc-link-search=native={dir}");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
    }
    println!("cargo:rustc-link-lib=dylib=mpv");
    println!("cargo:rustc-link-lib=framework=OpenGL");
}
