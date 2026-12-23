fn main() {
    println!("cargo:rerun-if-changed=assets/codrar.ico");
    #[cfg(windows)]
    {
        // Sem isto o programa nem abriria nas edições N do Windows, que vêm sem Media Foundation.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfplat.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/codrar.ico");
        res.set("ProductName", "CODRAR");
        res.set("FileDescription", "CODRAR");
        res.compile().expect("recursos do Windows");
    }
}
