//! Stamps the exe with what Task Manager and the file's properties show.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    winresource::WindowsResource::new()
        .set("ProductName", "Nilam")
        .set("FileDescription", "nilam - Nilam command-line tool")
        .set("CompanyName", "jithin-jz")
        .set("OriginalFilename", "nilam.exe")
        .set("LegalCopyright", "Copyright (c) 2026 jithin-jz. MIT licence.")
        .compile()
}
