#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod band;
mod checkup;
mod config;
mod disk;
mod drag;
mod drop;
mod edit;
mod editor;
mod find;
mod fields;
mod figure;
mod grid;
mod jump;
mod motion;
mod panels;
mod player;
mod preview;
mod shelf;
mod shell;
mod solid;
mod suggest;
mod tabs;
mod theme;
mod tools;
mod tree;
mod verify;
mod views;

use rustyrar_core::cod::t;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// A janela chegou a abrir: daí em diante, uma falha não é da placa de vídeo.
static OPENED: AtomicBool = AtomicBool::new(false);

/// O que fazer assim que a janela abrir, vindo da linha de comando ou do menu do Explorer.
#[derive(Default, Clone)]
pub struct Startup {
    pub open: Option<PathBuf>,
    pub item: Option<String>,
    pub capture: Option<PathBuf>,
    /// A ferramenta que aparece na captura.
    pub show: Option<String>,
    pub action: Option<Action>,
    pub direct3d: bool,
}

#[derive(Clone)]
pub enum Action {
    ExtractHere(PathBuf),
    ExtractToFolder(PathBuf),
    ExtractTo(PathBuf),
    Compress(PathBuf),
}

fn parse() -> Startup {
    let mut s = Startup::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        let mut next = || args.next().map(PathBuf::from);
        match a.to_str() {
            Some("--extrair-aqui") => s.action = next().map(Action::ExtractHere),
            Some("--extrair-pasta") => s.action = next().map(Action::ExtractToFolder),
            Some("--extrair-para") => s.action = next().map(Action::ExtractTo),
            Some("--compactar") => s.action = next().map(Action::Compress),
            Some("--item") => s.item = next().map(|p| p.to_string_lossy().into_owned()),
            Some("--direct3d") => s.direct3d = true,
            Some("--captura") => s.capture = next(),
            Some("--mostrar") => s.show = next().map(|p| p.to_string_lossy().into_owned()),
            _ => s.open = Some(PathBuf::from(a)),
        }
    }
    s
}

fn main() {
    // Usado pelo desinstalador.
    if std::env::args_os().nth(1).is_some_and(|a| a == "--remover-integracao") {
        shell::forget();
        return;
    }
    let startup = parse();
    let cfg = config::Config::load();
    cfg.apply_language();
    cfg.apply_scripts();
    shell::repair();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/codrar.png")).unwrap_or_default();
    let run = |renderer| {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("CODRAR")
                .with_icon(icon.clone())
                .with_inner_size([1280.0, 780.0])
                .with_min_inner_size([960.0, 520.0])
                .with_drag_and_drop(true),
            renderer,
            // Com arquivos na área de transferência, a biblioteca não avisaria do Ctrl+V.
            clipboard_shortcuts: false,
            centered: true,
            ..Default::default()
        };
        let startup = startup.clone();
        let create: eframe::AppCreator<'_> = Box::new(move |cc| {
            OPENED.store(true, Ordering::Relaxed);
            // O que a pessoa escolheu nas opções vale mais do que o que o Plutonium diz.
            rustyrar_core::games::find();
            Ok(Box::new(app::App::new(cc.egui_ctx.clone(), startup)))
        });
        eframe::run_native("CODRAR", options, create)
    };
    let result = if startup.direct3d {
        run(eframe::Renderer::Wgpu).map_err(|e| e.to_string())
    } else {
        // Sem OpenGL utilizável a biblioteca pode entrar em pânico em vez de devolver erro.
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(eframe::Renderer::Glow)));
        if !matches!(first, Ok(Ok(()))) && !OPENED.load(Ordering::Relaxed) {
            let again = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--direct3d").args(std::env::args_os().skip(1)).spawn());
            if again.is_ok() {
                return;
            }
        }
        first.unwrap_or_else(|_| Ok(())).map_err(|e| e.to_string())
    };
    rustyrar_core::close_cod_archive();
    rustyrar_core::gsc::close();
    drag::close();
    if let Err(e) = result {
        rfd::MessageDialog::new()
            .set_title("CODRAR")
            .set_description(t!("Não foi possível abrir a janela: {e}", "The window could not be opened: {e}"))
            .show();
    }
}

use eframe::egui;
