fn main() {
    println!("cargo:rerun-if-changed=steam-pulse.manifest");
    if std::env::var("TARGET").is_ok_and(|target| target.ends_with("windows-msvc")) {
        // Opt in only for the desktop binary. No system-wide heap settings change.
        println!("cargo:rustc-link-arg-bin=steam-pulse=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=steam-pulse=/MANIFESTINPUT:steam-pulse.manifest");
    }
}
