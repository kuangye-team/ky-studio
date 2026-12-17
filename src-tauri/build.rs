use std::{env, io, path::Path, process::Command};

fn main() -> io::Result<()> {
    for path in [
        "../scripts/pack-resources.mjs",
        "../ssg/dist",
        "../shared",
        "../api/resources",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    let status = Command::new("node")
        .args([
            "../scripts/pack-resources.mjs",
            "../ssg/dist",
            "../temp/artifacts/desktop-resources/resources.pak",
        ])
        .status()?;
    if !status.success() {
        return Err(io::Error::other("Could not package desktop resources."));
    }
    tauri_build::build();

    let out = env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR");
    let target = Path::new(&out)
        .ancestors()
        .find(|dir| dir.ends_with("build"))
        .and_then(Path::parent)
        .expect("Could not locate the Tauri resource directory");
    // Cargo can place test executables at different depths below the resource directory.
    println!(
        "cargo:rustc-env=KY_STUDIO_DESKTOP_RESOURCES={}",
        target.display()
    );

    Ok(())
}
