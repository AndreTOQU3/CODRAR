//! Remove o que o instalador gravou. As preferências, em `%APPDATA%\CODRAR`, ficam.
#![windows_subsystem = "windows"]
use instalador::{EXE, UNINSTALLER, dialog, folder, is_ours, shortcuts, tr, unregister};
use std::path::Path;
use std::{env, fs, io, process};

const FILES: [&str; 7] = [EXE, "LICENSE.txt", "THIRD-PARTY.txt", "README.md", "README.pt-BR.md", "MANUAL.md", "MANUAL.pt-BR.md"];

fn remove(dir: &Path) -> io::Result<()> {
    let gone = |path: &Path| match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    let exe = dir.join(EXE);
    // Com o programa aberto, o Windows não deixa abrir o executável para gravação: nada foi mexido ainda.
    if exe.exists() {
        fs::OpenOptions::new().write(true).open(&exe)?;
        // Tira o menu do Explorer, se foi esta cópia que o pôs.
        let _ = process::Command::new(&exe).arg("--remover-integracao").status();
    }
    for link in shortcuts()? {
        if is_ours(&link, &exe) {
            gone(&link)?;
        }
    }
    for name in FILES {
        gone(&dir.join(name))?;
    }
    unregister()?;
    // Um programa aberto não pode se apagar, mas pode mudar de lugar: assim a pasta fica vazia.
    let away = env::temp_dir().join(format!("CODRAR-desinstalar-{}.exe", process::id()));
    let _ = fs::rename(dir.join(UNINSTALLER), away);
    // Só sai se estiver vazia: arquivos da pessoa ficam.
    let _ = fs::remove_dir(dir);
    Ok(())
}

fn main() {
    let silent = env::args().any(|a| a == "--silencioso");
    let dir = match folder() {
        Ok(dir) => dir,
        Err(_) => process::exit(1),
    };
    if !silent {
        let text = tr("Os seus pacotes e as suas preferências não são apagados.", "Your packages and your settings are not deleted.");
        if dialog(tr("Desinstalar o CODRAR?", "Uninstall CODRAR?"), text, &[tr("Desinstalar", "Uninstall"), tr("Cancelar", "Cancel")], None).0 != Some(0) {
            return;
        }
    }
    let result = remove(&dir);
    if !silent {
        match &result {
            Ok(()) => dialog(tr("O CODRAR foi desinstalado", "CODRAR was uninstalled"), "", &[tr("Fechar", "Close")], None),
            Err(e) => {
                let text = format!("{}\n\n{e}", tr("Feche todas as janelas do CODRAR e tente de novo.", "Close every CODRAR window and try again."));
                dialog(tr("O CODRAR não foi desinstalado", "CODRAR was not uninstalled"), &text, &[tr("Fechar", "Close")], None)
            }
        };
    }
    if result.is_err() {
        process::exit(1);
    }
}
