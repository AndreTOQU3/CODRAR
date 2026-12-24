//! Ir de uma chamada até a função, no próprio texto, em outro script do mod ou num script do jogo.
use crate::app::{App, Msg};
use crate::shelf;
use eframe::egui;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::scripts::{self, Found, Place, Wanted};
use rustyrar_core::library::Library;
use rustyrar_core::*;

impl App {
    /// Vai até a função que está no cursor do texto aberto.
    pub fn jump(&mut self) {
        let Some(e) = self.tabs.current().filter(|e| e.client().is_some()) else { return };
        let Some(want) = e.chosen(&self.ctx).and_then(|c| scripts::wanted(&e.text, c.0)) else {
            self.status = tr("Clique no nome de uma função primeiro.", "Click a function name first.").into();
            return;
        };
        // Se ela está aqui, não há o que procurar.
        if want.from.is_empty() || scripts::tidy(&e.path()).ends_with(&want.from) {
            if let Some(line) = scripts::line_of(&e.text, &want.name) {
                let at = self.tabs.at;
                self.tabs.all[at].go((line, 1), want.name.chars().count());
                return;
            }
        }
        let (text, here, password) = (e.text.clone(), Place { file: e.file.clone(), entry: e.entry.clone() }, e.password());
        // Um script solto procura na pasta do mod inteiro, e não só na dele.
        let target = if e.entry.is_some() { e.file.clone() } else { root(&e.file) };
        let game = crate::suggest::game_of(&e.file).unwrap_or_else(|| self.likely_game());
        let place = games::root(game).map(|r| (r, shelf::index(game)));
        let name = if want.name.is_empty() { want.from.replace('/', "\\") } else { want.name.clone() };
        self.start(t!("Procurando {name}", "Looking for {name}"), move |tracker, cancel| {
            let library = || place.as_ref().and_then(|(root, index)| Library::open(root, index.as_deref(), tracker, cancel).ok());
            let result = scripts::locate(&want, &text, &here, &target, password.as_deref(), game, &library, tracker, cancel);
            Msg::Located(want, result)
        });
    }

    pub fn located(&mut self, want: Wanted, r: Result<Found, RustyRarError>) {
        let name = if want.name.is_empty() { want.from.replace('/', "\\") } else { want.name.clone() };
        self.status = match r {
            Ok(Found::At { place, line }) => {
                self.status.clear();
                return self.open_at(place.file, place.entry, (line, 1), want.name.chars().count());
            }
            Ok(Found::Own(Some((least, most)))) if least == most => t!("{name} é uma função do próprio jogo. Valores que ela recebe: {least}.", "{name} is a function of the game itself. Values it takes: {least}."),
            Ok(Found::Own(Some((least, most)))) => t!("{name} é uma função do próprio jogo. Valores que ela recebe: de {least} a {most}.", "{name} is a function of the game itself. Values it takes: {least} to {most}."),
            Ok(Found::Own(None)) => t!("{name} é uma função do próprio jogo, sem script para abrir.", "{name} is a function of the game itself, with no script to open."),
            Ok(Found::Game(path)) => t!("{name} está em {path}, um script do jogo. Para abrir daqui, escolha a pasta do jogo em Ferramentas, Procurar no jogo inteiro.", "{name} is in {path}, a game script. To open it from here, choose the game folder in Tools, Search the whole game."),
            Ok(Found::Nowhere) => t!("{name} não foi achado no mod nem no jogo.", "{name} was not found in the mod or the game."),
            Err(e) => return self.stopped(e),
        };
    }
}

/// A pasta do mod de um script solto: a que está dentro de `mods` ou `raw`. Fora delas, a pasta dele.
fn root(file: &std::path::Path) -> std::path::PathBuf {
    let named = |d: &std::path::Path, n: &str| d.file_name().is_some_and(|x| x.eq_ignore_ascii_case(n));
    let up = file.ancestors().skip(1).find(|d| named(d, "raw") || d.parent().is_some_and(|p| named(p, "mods")));
    up.or(file.parent()).unwrap_or(file).to_path_buf()
}

/// Ctrl+clique num texto, ou F12 com o cursor nele. Vale o Ctrl do clique, mesmo que ele seja solto junto com o botão.
pub fn asked(ui: &egui::Ui, r: &egui::Response) -> bool {
    r.clicked() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::PointerButton { pressed: false, modifiers, .. } if modifiers.command))) || r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F12))
}
