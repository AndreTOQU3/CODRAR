//! Instala o CODRAR em `%LOCALAPPDATA%\Programs\CODRAR`, sem pedir administrador.
//!
//! `--silencioso` instala sem perguntas; `--sem-atalho` não põe atalho na área de trabalho.
#![windows_subsystem = "windows"]
use instalador::{EXE, dialog, folder, make_shortcut, register, shortcuts, tr};
use std::path::Path;
use std::{env, fs, io, process};

include!(concat!(env!("OUT_DIR"), "/files.rs"));

fn install(dir: &Path, desktop: bool) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    // Primeiro grava tudo com outro nome: se algo falhar, a versão instalada continua inteira.
    let mut bytes = 0;
    let mut ready = Vec::new();
    for (name, packed) in FILES {
        let data = zstd::decode_all(*packed)?;
        bytes += data.len() as u64;
        let new = dir.join(format!("{name}.novo"));
        fs::write(&new, data)?;
        ready.push((new, dir.join(name)));
    }
    // O programa vai antes dos outros: ele é o que pode estar aberto.
    ready.sort_by_key(|(_, path)| !path.ends_with(EXE));
    for (new, path) in &ready {
        if let Err(e) = fs::rename(new, path) {
            for (new, _) in &ready {
                let _ = fs::remove_file(new);
            }
            return Err(e);
        }
    }
    let exe = dir.join(EXE);
    let [menu, desk] = shortcuts()?;
    make_shortcut(&menu, &exe)?;
    if desktop {
        make_shortcut(&desk, &exe)?;
    }
    register(dir, bytes)
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let silent = has("--silencioso");
    let fail = |text: &str| {
        if !silent {
            dialog(tr("O CODRAR não foi instalado", "CODRAR was not installed"), text, &[tr("Fechar", "Close")], None);
        }
        process::exit(1);
    };
    let dir = match folder() {
        Ok(dir) if !FILES.is_empty() => dir,
        Ok(_) => return fail(tr("Este instalador foi compilado sem os arquivos do programa.", "This installer was built without the program files.")),
        Err(e) => return fail(&e.to_string()),
    };
    let mut desktop = !has("--sem-atalho");
    if !silent {
        let title = format!("{} CODRAR {}", tr("Instalar o", "Install"), env!("CARGO_PKG_VERSION"));
        let text = format!(
            "{}\n\n{}\n\n{}",
            tr("O programa será instalado só para o seu usuário, em:", "The program will be installed for your user only, in:"),
            dir.display(),
            tr("Software livre sob a licença GPL-3.0, sem nenhuma garantia. O texto da licença fica na pasta do programa.", "Free software under the GPL-3.0 license, with no warranty. The license text is placed in the program folder."),
        );
        let (button, checked) =
            dialog(&title, &text, &[tr("Instalar", "Install"), tr("Cancelar", "Cancel")], Some(tr("Criar um atalho na área de trabalho", "Create a desktop shortcut")));
        if button != Some(0) {
            return;
        }
        desktop = checked;
    }
    while let Err(e) = install(&dir, desktop) {
        // 5 e 32: o arquivo está em uso.
        let busy = matches!(e.raw_os_error(), Some(5 | 32));
        if silent || !busy {
            return fail(&e.to_string());
        }
        let text = tr("Feche todas as janelas do CODRAR e tente de novo.", "Close every CODRAR window and try again.");
        if dialog(tr("O CODRAR está aberto", "CODRAR is open"), text, &[tr("Tentar de novo", "Try again"), tr("Cancelar", "Cancel")], None).0 != Some(0) {
            return;
        }
    }
    if !silent {
        let text = tr(
            "Ele está no Menu Iniciar. Para abrir os pacotes com dois cliques, ligue a integração com o Explorer em Opções.",
            "It is in the Start menu. To open packages with a double click, turn on the Explorer integration in Settings.",
        );
        if dialog(tr("O CODRAR foi instalado", "CODRAR was installed"), text, &[tr("Abrir o CODRAR", "Open CODRAR"), tr("Fechar", "Close")], None).0 == Some(0) {
            let _ = process::Command::new(dir.join(EXE)).current_dir(&dir).spawn();
        }
    }
}
