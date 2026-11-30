fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/pictorial.manifest");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set_manifest_file("assets/pictorial.manifest");
        res.set("ProductName", "Pictorial");
        res.set("FileDescription", "Pictorial");
        res.set("CompanyName", "Farika");
        res.set("OriginalFilename", "Pictorial.exe");
        res.set("InternalName", "Pictorial");
        res.set("FileVersion", "0.2.0");
        res.set("ProductVersion", "0.2.0");
        res.set_version_info(winresource::VersionInfo::FILEVERSION, 0x0000_0002_0000_0000);
        res.set_version_info(
            winresource::VersionInfo::PRODUCTVERSION,
            0x0000_0002_0000_0000,
        );
        res.compile().expect("Failed to compile Windows resources");
    }
}
