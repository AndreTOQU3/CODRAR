//! Integração com o Explorer, só para o usuário atual e reversível.
#[cfg(windows)]
mod imp {
    use rustyrar_core::cod::lang::{english, tr};
    use std::io::{ErrorKind, Result};
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    use winreg::{RegKey, enums::*};

    const COD: [&str; 5] = [".ff", ".iwd", ".ipak", ".sabs", ".sabl"];
    const COMMON: [&str; 7] = [".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".zst"];
    const PROG: &str = "CODRAR.Pacote";
    const ROOT: &str = r"Software\Classes";
    /// Qualquer arquivo e qualquer pasta.
    const ANY: [&str; 2] = ["*", "Directory"];

    fn user() -> RegKey {
        RegKey::predef(HKEY_CURRENT_USER)
    }

    pub fn enabled() -> bool {
        user().open_subkey(format!(r"{ROOT}\{PROG}")).is_ok()
    }

    pub fn set(on: bool) -> Result<()> {
        let r = apply(ROOT, on);
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        r
    }

    /// Versão, idioma e executável com que o menu foi registrado.
    fn stamp() -> Result<String> {
        Ok(format!("{}|{}|{}", env!("CARGO_PKG_VERSION"), if english() { "en" } else { "pt" }, std::env::current_exe()?.display()))
    }

    /// Refaz o registro se ele veio de outra versão, de outro idioma ou de outra pasta.
    pub fn repair() {
        let Ok(k) = user().open_subkey(format!(r"{ROOT}\{PROG}")) else { return };
        if stamp().is_ok_and(|s| k.get_value::<String, _>("Registro").ok() != Some(s)) {
            let _ = set(true);
        }
    }

    /// Desfaz o registro, se foi este executável que o fez.
    pub fn forget() {
        let Ok(k) = user().open_subkey(format!(r"{ROOT}\{PROG}")) else { return };
        let exe = std::env::current_exe().map(|e| format!("|{}", e.display())).unwrap_or_default();
        if !exe.is_empty() && k.get_value::<String, _>("Registro").is_ok_and(|s| s.to_lowercase().ends_with(&exe.to_lowercase())) {
            let _ = set(false);
        }
    }

    fn remove(key: String) -> Result<()> {
        match user().delete_subkey_all(key) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Submenu "CODRAR" com um comando por linha.
    fn menu(root: &str, class: &str, exe: &str, items: &[(&str, &str)]) -> Result<()> {
        let base = format!(r"{root}\{class}\shell\CODRAR");
        remove(base.clone())?;
        let (k, _) = user().create_subkey(&base)?;
        k.set_value("MUIVerb", &"CODRAR")?;
        k.set_value("Icon", &format!("{exe},0"))?;
        k.set_value("SubCommands", &"")?;
        for (i, (label, option)) in items.iter().enumerate() {
            let (k, _) = user().create_subkey(format!(r"{base}\shell\{}", i + 1))?;
            k.set_value("MUIVerb", label)?;
            k.set_value("Icon", &format!("{exe},0"))?;
            k.create_subkey("command")?.0.set_value("", &format!("\"{exe}\" {option}\"%1\""))?;
        }
        Ok(())
    }

    fn apply(root: &str, on: bool) -> Result<()> {
        // Entradas soltas que a versão 0.2.0 criava.
        for ext in COD.iter().chain(&COMMON) {
            for v in ["Abrir", "ExtrairAqui", "ExtrairPasta"] {
                remove(format!(r"{root}\SystemFileAssociations\{ext}\shell\CODRAR.{v}"))?;
            }
        }
        for class in ANY {
            remove(format!(r"{root}\{class}\shell\CODRAR.Compactar"))?;
        }
        if !on {
            for ext in COD {
                // Só desfaz a associação que este programa criou.
                if let Ok(k) = user().open_subkey_with_flags(format!(r"{root}\{ext}"), KEY_READ | KEY_WRITE) {
                    if k.get_value::<String, _>("").is_ok_and(|v| v == PROG) {
                        k.delete_value("")?;
                    }
                }
            }
            for ext in COD.iter().chain(&COMMON) {
                remove(format!(r"{root}\SystemFileAssociations\{ext}\shell\CODRAR"))?;
            }
            for class in ANY {
                remove(format!(r"{root}\{class}\shell\CODRAR"))?;
            }
            return remove(format!(r"{root}\{PROG}"));
        }
        let exe = std::env::current_exe()?.to_string_lossy().into_owned();
        let (k, _) = user().create_subkey(format!(r"{root}\{PROG}"))?;
        k.set_value("", &tr("Pacote de Call of Duty", "Call of Duty package"))?;
        k.create_subkey("DefaultIcon")?.0.set_value("", &format!("{exe},0"))?;
        k.create_subkey(r"shell\open\command")?.0.set_value("", &format!("\"{exe}\" \"%1\""))?;
        for ext in COD {
            let (k, _) = user().create_subkey(format!(r"{root}\{ext}"))?;
            // Respeita uma associação que já exista.
            if k.get_value::<String, _>("").unwrap_or_default().is_empty() {
                k.set_value("", &PROG)?;
            }
        }
        let compress = (tr("Compactar…", "Compress…"), "--compactar ");
        let items = [
            (tr("Abrir com CODRAR", "Open with CODRAR"), ""),
            (tr("Extrair para…", "Extract to…"), "--extrair-para "),
            (tr("Extrair aqui", "Extract here"), "--extrair-aqui "),
            (tr("Extrair em uma pasta com o nome do pacote", "Extract to a folder named after the package"), "--extrair-pasta "),
            compress,
        ];
        for ext in COD.iter().chain(&COMMON) {
            menu(root, &format!(r"SystemFileAssociations\{ext}"), &exe, &items)?;
        }
        for class in ANY {
            menu(root, class, &exe, &[compress])?;
        }
        k.set_value("Registro", &stamp()?)
    }

    #[test]
    fn liga_e_desliga_sem_tocar_no_que_ja_existia() {
        let root = format!(r"Software\CODRAR-teste-{}", std::process::id());
        let value = |key: &str| user().open_subkey(format!(r"{root}\{key}")).and_then(|k| k.get_value::<String, _>("")).ok();
        user().create_subkey(format!(r"{root}\.iwd")).unwrap().0.set_value("", &"outro").unwrap();
        let old = r"SystemFileAssociations\.sabs\shell\CODRAR.ExtrairAqui";
        user().create_subkey(format!(r"{root}\{old}")).unwrap().0.set_value("", &"antigo").unwrap();
        apply(&root, true).unwrap();
        assert_eq!(value(".ff").as_deref(), Some(PROG));
        assert_eq!(value(".iwd").as_deref(), Some("outro"));
        assert_eq!(value(old), None);
        assert!(value(r"SystemFileAssociations\.sabs\shell\CODRAR\shell\3\command").unwrap().ends_with("--extrair-aqui \"%1\""));
        assert!(value(r"*\shell\CODRAR\shell\1\command").unwrap().ends_with("--compactar \"%1\""));
        apply(&root, false).unwrap();
        assert_eq!(value(".ff"), None);
        assert_eq!(value(".iwd").as_deref(), Some("outro"));
        for gone in [PROG, r"SystemFileAssociations\.sabs\shell\CODRAR", r"*\shell\CODRAR", r"Directory\shell\CODRAR"] {
            assert!(user().open_subkey(format!(r"{root}\{gone}")).is_err());
        }
        user().delete_subkey_all(&root).unwrap();
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn enabled() -> bool {
        false
    }
    pub fn repair() {}
    pub fn forget() {}
    pub fn set(_: bool) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}
pub use imp::{enabled, forget, repair, set};
