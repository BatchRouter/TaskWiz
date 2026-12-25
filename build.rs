fn main() {
    println!("cargo:rerun-if-changed=assets/taskwiz.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        for name in ["taskwiz", "twz", "taskwiz-desktop"] {
            winresource::WindowsResource::new()
                .set_icon("assets/taskwiz.ico")
                .set("CompanyName", "BatchRouter")
                .set("ProductName", "TaskWiz")
                .set("FileDescription", "TaskWiz process monitor")
                .set("OriginalFilename", &format!("{name}.exe"))
                .compile_for(name)
                .expect("compile the TaskWiz Windows icon resource");
        }
    }
}
