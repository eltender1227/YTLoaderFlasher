fn main() {
    slint_build::compile("ui/principal.slint").expect("no se pudo compilar la interfaz");

    // Icono y datos del .exe (lo que se ve en el Explorador, la barra de tareas y las Propiedades)
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=icon.ico");
        winresource::WindowsResource::new()
            .set_icon("icon.ico")
            .set("ProductName", "YTLoader Flasher")
            .set("FileDescription", "YTLoader Flasher")
            .set("OriginalFilename", "YTLoader Flasher.exe")
            .set("LegalCopyright", "MIT License")
            .compile()
            .expect("no se pudo incrustar el icono en el .exe");
    }
}
