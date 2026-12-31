fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/app.ico")
        .set("ProductName", "Soochow Campus AutoLogin")
        .set("FileDescription", "Soochow University Campus AutoLogin")
        .set("OriginalFilename", "campus-autologin.exe")
        .compile()
        .expect("compile Windows icon and version resources");
}
