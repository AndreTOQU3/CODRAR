//! Junta em um arquivo só o que o instalador grava: a pasta vem em `CODRAR_ARQUIVOS`.
use std::path::Path;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-env-changed=CODRAR_ARQUIVOS");
    let mut names = Vec::new();
    let out = env::var("OUT_DIR").unwrap();
    let mut code = String::from("pub const FILES: &[(&str, &[u8])] = &[\n");
    if let Ok(folder) = env::var("CODRAR_ARQUIVOS") {
        println!("cargo:rerun-if-changed={folder}");
        for file in fs::read_dir(&folder).expect("pasta CODRAR_ARQUIVOS").flatten() {
            println!("cargo:rerun-if-changed={}", file.path().display());
            names.push(file.file_name().into_string().unwrap());
        }
        names.sort();
        for (i, name) in names.iter().enumerate() {
            let data = zstd::encode_all(&fs::read(Path::new(&folder).join(name)).unwrap()[..], 19).unwrap();
            let packed = Path::new(&out).join(format!("{i}.zst"));
            fs::write(&packed, data).unwrap();
            code += &format!("    ({name:?}, include_bytes!({packed:?})),\n");
        }
    }
    fs::write(Path::new(&out).join("files.rs"), code + "];\n").unwrap();

    let mut res = winresource::WindowsResource::new();
    res.set_icon("../desktop/assets/codrar.ico");
    res.set("ProductName", "CODRAR");
    res.set("FileDescription", "CODRAR Setup");
    // Sem pedir administrador, e com as caixas de diálogo atuais do Windows.
    res.set_manifest(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings><dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness></windowsSettings></application>
</assembly>"#,
    );
    res.compile().expect("recursos do Windows");
}
