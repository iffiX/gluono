//! Builds the access list of the window program's commands, and on Windows
//! its resource file with the icon.

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "host_request",
        "host_pick_folder",
        "host_pick_file",
        "host_open_url",
        "host_quit",
    ]);
    let windows =
        tauri_build::WindowsAttributes::new().window_icon_path("../../images/icons/gluono.ico");
    let attributes = tauri_build::Attributes::new()
        .app_manifest(manifest)
        .windows_attributes(windows);
    if let Err(error) = tauri_build::try_build(attributes) {
        println!("cargo::error={error:#}");
    }
}
