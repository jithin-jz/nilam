//! Stamps the exe: icon, manifest, and the version Task Manager shows.

fn main() -> std::io::Result<()> {
    const ICON: &str = "../../../assets/app.ico";
    const MANIFEST: &str = "../../../app.manifest";
    println!("cargo::rerun-if-changed={ICON}");
    println!("cargo::rerun-if-changed={MANIFEST}");

    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set_manifest_file(MANIFEST)
        .set("ProductName", "Nilam")
        .set("FileDescription", "Nilam")
        .set("CompanyName", "jithin-jz")
        .set("LegalCopyright", "Copyright (c) 2026 jithin-jz. MIT licence.");
    resource.compile()
}
