//! Gives nimbo.exe its icon and version information.
fn main() {
    println!("cargo::rerun-if-changed=icon/nimbo.ico");
    // Resource 1, which `system::icon` loads.
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("icon/nimbo.ico").set("ProductName", "Nimbo").set("FileDescription", "Nimbo").compile().unwrap();
}
