//! A busca no jogo inteiro, e tudo o que há numa pasta carregada: em que pacote está cada item, e o botão que o traz para o pacote aberto com tudo o que ele usa.
use crate::app::{App, Kind, Msg, Pick, View, file_name};
use crate::config;
use crate::edit::{Act, Edit};
use crate::panels::{Panel, header};
use crate::solid::thousands;
use crate::theme;
use crate::tools::GAMES;
use crate::tree::Tree;
use crate::views::{icon_color, muted};
use eframe::egui::{self, Align, Key, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::library::{Hits, Library};
use rustyrar_core::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Mais do que isto ninguém lê, e a lista ficaria lenta.
const MOST: usize = 2000;
/// Na pasta carregada, a lista está em ordem e pode ser percorrida.
const MANY: usize = 50_000;

/// Uma pasta carregada, ou vários arquivos: o que há neles também completa a prévia dos outros pacotes.
pub struct Loaded {
    pub library: Arc<Library>,
    /// O que a pessoa escolheu, para ler de novo.
    pub paths: Vec<PathBuf>,
    /// Quantos itens há de cada tipo.
    pub counts: BTreeMap<u8, usize>,
    pub tree: Tree,
}

impl Loaded {
    pub fn name(&self) -> String {
        if let [one] = &self.paths[..] { file_name(one) } else { t!("{} arquivos", "{} files", self.paths.len()) }
    }

    pub fn read(paths: Vec<PathBuf>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Self, RustyRarError> {
        // O índice da última pasta fica guardado, para ela abrir depressa da próxima vez.
        let saved = config::folder().filter(|_| matches!(&paths[..], [one] if one.is_dir())).map(|d| d.join("pasta.idx"));
        let library = Library::folder(&paths, saved.as_deref(), tracker, cancel)?;
        let mut counts = BTreeMap::new();
        for (item, _) in library.packages.iter().flat_map(|p| p.items()).filter(|i| !i.1) {
            *counts.entry(Kind::of(item) as u8).or_default() += 1;
        }
        let tree = Tree::new(&library, &paths);
        Ok(Self { library: Arc::new(library), paths, counts, tree })
    }
}

pub struct Shelf {
    game: Game,
    /// Mostra a pasta carregada, e não um jogo.
    pub folder: bool,
    /// Só os itens de um dos pacotes.
    only: Option<usize>,
    library: Option<Arc<Library>>,
    items: usize,
    search: String,
    pub kind: Option<Kind>,
    hits: Hits,
    /// As linhas da pasta carregada: um pacote, ou um item que está nele.
    lines: Vec<Result<usize, usize>>,
    chosen: BTreeSet<String>,
    /// O último item clicado, e o pacote escolhido entre os que o têm.
    last: Option<usize>,
    from: usize,
    pub focus: bool,
}

pub fn index(game: Game) -> Option<PathBuf> {
    Some(config::folder()?.join(format!("jogo-{}.idx", match game { Game::WorldAtWar => "waw", Game::BlackOps => "bo1", Game::BlackOps2 => "bo2" })))
}

fn title(game: Game) -> &'static str {
    GAMES.iter().find(|g| g.0 == game).map_or("", |g| g.1)
}

impl Shelf {
    fn new(game: Game, folder: bool) -> Self {
        Self { game, folder, only: None, library: None, items: 0, search: String::new(), kind: None, hits: Hits::default(), lines: Vec::new(), chosen: BTreeSet::new(), last: None, from: 0, focus: true }
    }

    pub fn find(&mut self) {
        let kind = self.kind;
        let fits = |p: &str| kind.is_none_or(|k| Kind::of(p) == k || k == Kind::Other && Kind::of(p) == Kind::Package);
        let found = |l: &Arc<Library>| match self.folder {
            // Sem nada escolhido, a pasta se vê melhor na árvore.
            true if self.idle() => Hits::default(),
            true => l.sorted(&self.search, &fits, self.only, MANY),
            false => l.find(&self.search, &fits, MOST),
        };
        self.hits = self.library.as_ref().map(found).unwrap_or_default();
        self.lines.clear();
        for (i, h) in self.hits.hits.iter().enumerate() {
            if self.folder && (i == 0 || self.hits.hits[i - 1].packages != h.packages) {
                self.lines.push(Err(h.packages[0]));
            }
            self.lines.push(Ok(i));
        }
        self.chosen.clear();
        self.last = None;
    }

    /// A pessoa ainda não disse o que procura.
    fn idle(&self) -> bool {
        self.search.trim().is_empty() && self.kind.is_none() && self.only.is_none()
    }

    fn choose(&mut self, row: usize, add: bool) {
        let item = self.hits.hits[row].item.clone();
        // Na pasta, cada linha é de um pacote só, e a escolha também.
        if !add || self.folder && !self.hits.hits[row].packages.contains(&self.from) {
            self.chosen.clear();
        }
        if !self.chosen.remove(&item) {
            self.chosen.insert(item);
        }
        // Continua no mesmo pacote, se ele também tem este item.
        if !self.hits.hits[row].packages.contains(&self.from) {
            self.from = self.hits.hits[row].packages.first().copied().unwrap_or(usize::MAX);
        }
        self.last = Some(row);
    }
}

impl App {
    /// O painel espera por saber onde está o jogo.
    pub fn shelf_ready(&mut self, game: Game) {
        if matches!(&self.panel, Some(Panel::Shelf(s)) if !s.folder && s.library.is_none() && s.game == game) && self.job.is_none() {
            self.read_library(game);
        }
    }

    /// O .ff aberto que pode receber itens. Um pacote do próprio jogo não conta.
    fn receiver(&self) -> Result<PathBuf, &'static str> {
        let need = tr("Abra o .ff do seu mod para trazer itens para ele", "Open your mod's .ff to bring items into it");
        let d = self.doc.as_ref().filter(|_| self.fast_file()).ok_or(need)?;
        if games::of(&d.path).is_some_and(|r| games::is_game(&r)) {
            return Err(tr("O pacote aberto é do próprio jogo. Abra o .ff do seu mod", "The open package belongs to the game itself. Open your mod's .ff"));
        }
        if !self.cfg.edit_mode {
            return Err(tr("Ligue o Modo de edição", "Turn on Edit mode"));
        }
        Ok(d.path.clone())
    }

    // ---- pasta carregada ----

    /// Lê tudo o que há numa pasta, ou nos arquivos escolhidos.
    pub fn load_folder(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.job.is_some() {
            return;
        }
        let name = if let [one] = &paths[..] { file_name(one) } else { t!("{} arquivos", "{} files", paths.len()) };
        self.start(t!("Carregando {name}", "Loading {name}"), move |tracker, cancel| Msg::Loaded(Loaded::read(paths, tracker, cancel).map(Box::new)));
    }

    pub fn folder_loaded(&mut self, r: Result<Box<Loaded>, RustyRarError>) {
        match r {
            Ok(l) => {
                library::set_loaded(Some(l.library.clone()));
                if let [one] = &l.paths[..] {
                    self.cfg.remember(one);
                }
                self.status = t!("Pasta carregada: {}.", "Folder loaded: {}.", l.name());
                let mut l = *l;
                if let Some(old) = &self.loaded {
                    l.tree.like(&old.tree);
                }
                if let Some(d) = &self.doc {
                    // O pacote aberto pode ter mudanças que ainda não foram gravadas.
                    l.tree.package_read(&d.path, &d.listing, self.cfg.hide_references);
                }
                let (root, before) = (l.library.root.clone(), self.loaded.replace(l).map(|o| o.library.root.clone()));
                // Ler a mesma pasta de novo não tira a pessoa de onde ela está.
                if before.as_ref() == Some(&root) && (self.doc.is_some() || self.in_loaded()) {
                    if self.doc.is_none() {
                        self.browse(self.folder.clone());
                    }
                } else if !root.as_os_str().is_empty() {
                    self.browse(root);
                }
            }
            Err(e) => self.stopped(e),
        }
    }

    /// Procura em tudo o que há na pasta carregada, ou mostra só um tipo.
    pub fn search_loaded(&mut self, kind: Option<Kind>) {
        let Some(l) = &self.loaded else { return };
        let mut s = Shelf::new(Game::BlackOps2, true);
        s.items = crate::tree::total(l);
        s.library = Some(l.library.clone());
        s.kind = kind;
        s.find();
        self.player.stop();
        self.view = None;
        self.show_panel(Panel::Shelf(s));
    }

    /// Esquece a pasta carregada. Nada muda no disco.
    pub fn forget_folder(&mut self) {
        self.loaded = None;
        library::set_loaded(None);
        if matches!(&self.panel, Some(Panel::Shelf(s)) if s.folder) {
            self.close_panel();
        }
    }

    pub fn pick_folder(&mut self) {
        let dir = self.folder.clone();
        self.pick(move || {
            let path = rfd::FileDialog::new().set_title(tr("Carregar uma pasta inteira", "Load a whole folder")).set_directory(dir).pick_folder()?;
            Some(Msg::Picked(Some(Pick::Load(path))))
        });
    }

    /// Onde a pasta carregada tem um item que o pacote aberto só cita.
    pub fn lent(&self, item: &str) -> Option<PathBuf> {
        let l = &self.loaded.as_ref()?.library;
        let here = self.doc.as_ref().map(|d| &d.path);
        let ff = |p: &PathBuf| Some(p) != here && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"));
        l.homes(&[item.to_owned()]).remove(0).into_iter().map(|k| l.place(k)).find(ff)
    }

    pub fn open_shelf(&mut self) {
        if let Some(Panel::Shelf(s)) = self.panel.as_mut().filter(|p| matches!(p, Panel::Shelf(s) if !s.folder)) {
            s.focus = true;
            return;
        }
        let game = self.likely_game();
        // Sem saber onde está o jogo do que está aberto, serve um que já se conhece.
        let game = if games::root(game).is_some() || self.doc.is_some() { game } else { GAMES.into_iter().rev().map(|g| g.0).find(|&g| games::root(g).is_some()).unwrap_or(game) };
        self.show_panel(Panel::Shelf(Shelf::new(game, false)));
        self.read_library(game);
    }

    /// Lê o índice do jogo. Da primeira vez, ele abre todos os pacotes.
    pub fn read_library(&mut self, game: Game) {
        let Some(root) = games::root(game) else { return };
        self.start(t!("Lendo os pacotes do {}", "Reading the packages of {}", title(game)), move |tracker, cancel| Msg::Library(game, Library::open(&root, index(game).as_deref(), tracker, cancel)));
    }

    pub fn library_read(&mut self, game: Game, r: Result<Library, RustyRarError>) {
        let Some(Panel::Shelf(s)) = self.panel.as_mut().filter(|p| matches!(p, Panel::Shelf(s) if !s.folder && s.game == game)) else { return };
        match r {
            Ok(l) => {
                s.items = l.packages.iter().map(library::Package::len).sum();
                s.library = Some(Arc::new(l));
                s.focus = true;
                s.find();
                self.status.clear();
            }
            Err(e) => self.stopped(e),
        }
    }

    pub fn shelf(&mut self, ui: &mut egui::Ui, s: &mut Shelf) -> bool {
        let mut other = None;
        let head = self.loaded.as_ref().filter(|_| s.folder).map_or(tr("Procurar no jogo inteiro", "Search the whole game").to_owned(), |l| t!("Procurar em {}", "Search in {}", l.name()));
        let mut close = header(ui, &head, |ui| {
            if s.folder {
                return;
            }
            for (g, name) in GAMES.into_iter().rev() {
                if ui.add_enabled(self.job.is_none(), egui::Button::selectable(s.game == g, name)).clicked() && s.game != g {
                    other = Some(g);
                }
            }
        });
        if let Some(g) = other {
            *s = Shelf { search: std::mem::take(&mut s.search), kind: s.kind, ..Shelf::new(g, false) };
        }
        close |= self.panel_escape();
        let Some(library) = s.library.clone() else {
            if other.is_some() {
                // O painel volta ao lugar antes de o índice chegar.
                self.read_library(s.game);
            }
            let known = games::root(s.game).is_some();
            let mut pick = false;
            let mut again = false;
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                if known {
                    ui.label(muted(if self.job.is_some() { tr("Lendo os pacotes do jogo. Isso só demora na primeira vez.", "Reading the game packages. This only takes a while the first time.") } else { tr("A leitura foi interrompida.", "The reading was interrupted.") }));
                    again = self.job.is_none() && ui.button(tr("Ler de novo", "Read again")).clicked();
                } else {
                    ui.label(t!("Diga onde está o {}: a pasta que tem a pasta zone dentro.", "Say where {} is: the folder that contains the zone folder.", title(s.game)));
                    ui.add_space(6.0);
                    pick = ui.add_enabled(!self.picking, theme::primary(tr("Escolher a pasta do jogo…", "Choose the game folder…"))).clicked();
                }
            });
            if again {
                self.read_library(s.game);
            }
            if pick {
                self.pick_game(s.game);
            }
            return close;
        };

        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let before = s.kind;
                // Na pasta carregada, os tipos ficam na barra ao lado.
                if !s.folder { egui::ComboBox::from_id_salt("tipo").width(120.0).selected_text(s.kind.map_or(tr("Todos os tipos", "All types"), Kind::label)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.kind, None, tr("Todos os tipos", "All types"));
                    for k in Kind::FILTERS {
                        ui.selectable_value(&mut s.kind, Some(k), k.label());
                    }
                }); }
                if s.folder && library.packages.len() > 1 {
                    let name = |k: usize| if library.packages[k].is_loose() { tr("Arquivos soltos", "Loose files").to_owned() } else { library.packages[k].path.display().to_string() };
                    let old = s.only;
                    egui::ComboBox::from_id_salt("pacote").width(170.0).selected_text(s.only.map_or(t!("Todos os pacotes ({})", "All packages ({})", library.packages.len()), |k| if library.packages[k].is_loose() { name(k) } else { file_name(&library.packages[k].path) })).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.only, None, tr("Todos os pacotes", "All packages"));
                        for k in 0..library.packages.len() {
                            ui.selectable_value(&mut s.only, Some(k), name(k));
                        }
                    });
                    if s.only != old {
                        s.find();
                    }
                }
                let r = ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut s.search).hint_text(tr("Parte do nome: ray gun, vending jugg, ak47…", "Part of the name: ray gun, vending jugg, ak47…")).align(egui::Align2::LEFT_CENTER));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Item a procurar", "Item to search for")));
                if std::mem::take(&mut s.focus) {
                    r.request_focus();
                }
                if r.changed() || s.kind != before {
                    s.find();
                }
            });
        });
        let n = s.hits.total;
        let line = match n {
            _ if s.folder && s.idle() => t!("{} itens em {} pacotes. Escreva parte do nome, ou escolha um tipo ao lado.", "{} items in {} packages. Type part of the name, or choose a type on the side.", thousands(s.items), library.packages.iter().filter(|p| !p.is_loose()).count()),
            0 if s.folder => tr("Nenhum item da pasta é assim.", "No item in the folder is like this.").into(),
            _ if !s.folder && s.search.trim().is_empty() && s.items == 1 => t!("1 item em {} pacotes. Escreva parte do nome para procurar.", "1 item in {} packages. Type part of the name to search.", library.packages.len()),
            _ if !s.folder && s.search.trim().is_empty() => t!("{} itens em {} pacotes. Escreva parte do nome para procurar.", "{} items in {} packages. Type part of the name to search.", thousands(s.items), library.packages.len()),
            0 => tr("Nenhum item do jogo tem este nome.", "No item in the game has this name.").into(),
            1 => tr("1 item", "1 item").into(),
            _ if n > s.hits.hits.len() => t!("{} itens. Aparecem os primeiros {}.", "{} items. The first {} are shown.", thousands(n), thousands(s.hits.hits.len())),
            _ => t!("{} itens", "{} items", thousands(n)),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(muted(line));
            if !library.unread.is_empty() {
                let names = library.unread.iter().map(|u| format!("{}: {}", u.0.display(), u.1)).collect::<Vec<_>>().join("\n");
                ui.label(muted(t!("· {} pacotes não foram lidos", "· {} packages could not be read", library.unread.len()))).on_hover_text(names);
            }
        });
        ui.add_space(4.0);
        let mut show = None;
        if let Some(row) = s.last {
            show = self.shelf_item(ui, s, &library, row);
        }
        let (mut clicked, mut open, mut whole) = (None, None, None);
        ui.style_mut().interaction.selectable_labels = false;
        let add = ui.input(|i| i.modifiers.command);
        TableBuilder::new(ui)
            .id_salt("jogo")
            .striped(true)
            .sense(Sense::click())
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(200.0).clip(true))
            .column(Column::initial(250.0).at_least(90.0).clip(true).resizable(true))
            .body(|body| {
                body.rows(24.0, s.lines.len(), |mut line| {
                    let i = match s.lines[line.index()] {
                        Ok(i) => i,
                        Err(k) => {
                            let p = &library.packages[k];
                            let (kind, name) = if p.is_loose() { (Kind::Folder, tr("Arquivos soltos", "Loose files").to_owned()) } else { (Kind::Package, p.path.display().to_string()) };
                            line.col(|ui| {
                                ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                                ui.add(egui::Label::new(RichText::new(&name).strong()).truncate());
                            });
                            line.col(|_| {});
                            let r = line.response();
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                            if r.double_clicked() && !p.is_loose() {
                                whole = Some(k);
                            }
                            return;
                        }
                    };
                    let h = &s.hits.hits[i];
                    line.set_selected(s.chosen.contains(&h.item) && (!s.folder || h.packages.contains(&s.from)));
                    let kind = Kind::of(&h.item);
                    if s.folder {
                        // Dentro de cada pacote, o nome de um lado e a pasta do outro.
                        let (dir, name) = h.item.rsplit_once('/').unwrap_or(("", &h.item));
                        line.col(|ui| {
                            ui.add_space(18.0);
                            ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                            ui.add(egui::Label::new(name).truncate());
                        });
                        line.col(|ui| {
                            ui.add(egui::Label::new(muted(dir)).truncate());
                        });
                    } else {
                    line.col(|ui| {
                        ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                        let (dir, name) = h.item.rsplit_once('/').unwrap_or(("", &h.item));
                        ui.label(if h.packages.is_empty() { muted(name) } else { RichText::new(name) });
                        ui.add(egui::Label::new(muted(dir)).truncate());
                    });
                    line.col(|ui| {
                        let name = |k: &usize| if library.packages[*k].is_loose() { tr("solto na pasta", "loose in the folder").to_owned() } else { file_name(&library.packages[*k].path) };
                        let text = match &h.packages[..] {
                            [] => t!("só citado em {}", "only mentioned in {}", h.cited),
                            [one] => name(one),
                            [one, rest @ ..] => format!("{} +{}", name(one), rest.len()),
                        };
                        ui.add(egui::Label::new(muted(text)).truncate());
                    });
                    }
                    let r = line.response();
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &h.item));
                    if r.double_clicked() {
                        open = Some(i);
                    } else if r.clicked() {
                        clicked = Some(i);
                    }
                });
            });
        if let Some(k) = whole {
            self.open(library.place(k));
        }
        if let Some(i) = clicked {
            s.choose(i, add);
            show = Some(s.from).filter(|&k| k != usize::MAX);
        }
        if let Some(k) = show {
            let item = s.last.map(|i| s.hits.hits[i].item.clone()).unwrap_or_default();
            self.preview_hit(&library, k, &item);
        }
        if let Some(i) = open.filter(|&i| !s.hits.hits[i].packages.is_empty()) {
            let k = if s.hits.hits[i].packages.contains(&s.from) { s.from } else { s.hits.hits[i].packages[0] };
            self.open_hit(&library, k, s.hits.hits[i].item.clone());
        }
        if ui.input(|i| i.key_pressed(Key::Enter)) && s.last.is_none() && !s.hits.hits.is_empty() && self.dialog.is_none() {
            s.choose(0, false);
        }
        close
    }

    fn preview_hit(&mut self, library: &Library, k: usize, item: &str) {
        if !library.packages[k].is_loose() {
            return self.preview_from(&library.place(k), item);
        }
        let file = library.root.join(item);
        self.player.stop();
        self.view = (Kind::of(item) != Kind::Package).then(|| View::new(file_name(&file), (file, None)));
        self.request_preview();
    }

    fn open_hit(&mut self, library: &Library, k: usize, item: String) {
        if library.packages[k].is_loose() { self.open(library.root.join(item)) } else { self.open_at_item(library.place(k), item) }
    }

    /// O item da prévia é de outro pacote, que não está aberto: diz como mudar esse item.
    pub fn foreign(&mut self) -> bool {
        let Some((from, _)) = self.view.as_ref().map(|v| v.request.clone()).filter(|r| self.doc.as_ref().is_none_or(|d| d.path != r.0)) else { return false };
        self.status = t!("Este item é de {}. Abra esse pacote para mudar o item.", "This item belongs to {}. Open that package to change the item.", file_name(&from));
        true
    }

    pub fn open_at_item(&mut self, package: PathBuf, item: String) {
        self.want_item = Some(item);
        self.open(package);
    }

    /// O que dá para fazer com o que está escolhido. Devolve o pacote que a pessoa quer ver na prévia.
    fn shelf_item(&mut self, ui: &mut egui::Ui, s: &mut Shelf, library: &Library, row: usize) -> Option<usize> {
        let mut show = None;
        let mut bring = None;
        let mut open = false;
        let receiver = self.receiver();
        let hit = s.hits.hits[row].clone();
        egui::Panel::bottom("achado").resizable(false).show_separator_line(true).frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, bottom: 2, ..Default::default() })).show(ui, |ui| {
            let title = if s.chosen.len() > 1 { t!("{} itens escolhidos", "{} chosen items", s.chosen.len()) } else { hit.item.clone() };
            ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
            if hit.packages.is_empty() {
                ui.label(muted(tr("Os pacotes só citam este item: o conteúdo dele não está em nenhum.", "The packages only mention this item: none of them has its content.")));
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(muted(tr("Está em:", "Found in:")));
                for &k in hit.packages.iter().take(24) {
                    let path = &library.packages[k].path;
                    let name = if library.packages[k].is_loose() { tr("solto na pasta", "loose in the folder").to_owned() } else { file_name(path) };
                    if ui.selectable_label(s.from == k, name).on_hover_text(path.display().to_string()).clicked() {
                        s.from = k;
                        show = Some(k);
                    }
                }
                if hit.packages.len() > 24 {
                    ui.label(muted(format!("+{}", hit.packages.len() - 24)));
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if library.packages[s.from].is_loose() {
                    open = ui.button(tr("Abrir", "Open")).clicked();
                    return;
                }
                let from = &library.packages[s.from].path;
                let ff = from.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"));
                let missing = s.chosen.iter().filter(|c| !s.hits.hits.iter().any(|h| &h.item == *c && h.packages.contains(&s.from))).count();
                let why = match &receiver {
                    _ if !ff => Some(tr("Este item está num .iwd. Abra o pacote e copie o arquivo", "This item is in a .iwd. Open the package and copy the file").to_owned()),
                    Err(why) => Some((*why).to_owned()),
                    Ok(to) if *to == library.place(s.from) => Some(tr("Este item já está no pacote aberto", "This item is already in the open package").to_owned()),
                    _ if missing > 0 => Some(t!("{} dos itens escolhidos não estão em {}", "{} of the chosen items are not in {}", missing, file_name(from))),
                    Ok(_) => None,
                };
                let label = receiver.as_ref().map_or(tr("Trazer para o mod", "Bring into the mod").to_owned(), |p| t!("Trazer para {}", "Bring into {}", file_name(p)));
                let r = ui.add_enabled(why.is_none() && self.job.is_none(), theme::primary(&label));
                let r = r.on_hover_text(tr("Copia o item com tudo o que ele usa: um modelo vem com os materiais e as imagens dele.", "Copies the item with everything it uses: a model comes with its materials and images."));
                if r.on_disabled_hover_text(why.unwrap_or_default()).clicked() {
                    bring = receiver.as_ref().ok().cloned();
                }
                open = ui.button(tr("Abrir o pacote", "Open the package")).clicked();
            });
        });
        if let Some(to) = bring {
            self.bring(&to, library.place(s.from), s.chosen.iter().cloned().collect());
        }
        if open {
            self.open_hit(library, s.from, hit.item);
        }
        show
    }

    /// Copia itens de um .ff para o que está aberto.
    pub fn bring(&mut self, to: &Path, from: PathBuf, items: Vec<String>) {
        match self.crossing(&from, to, &items) {
            Some(Ok(model)) => return self.model_from(from, Some(model), None),
            Some(Err(why)) => return self.dialog = Some(crate::app::Dialog::Error(why)),
            None => {}
        }
        let mut e = Edit::new(Act::Bring, crate::edit::counted(&items), to);
        let password = self.doc.as_ref().and_then(|d| d.password.clone());
        e.change = Some(ChangeOptions { archive: to.to_path_buf(), graft: Some(Graft { from, items }), existing: self.existing(), password, ..Default::default() });
        self.warn(e);
    }

    /// Para a captura e os testes: procura e escolhe o primeiro resultado.
    pub fn show_shelf(&mut self, words: &str) {
        if !matches!(self.panel, Some(Panel::Shelf(_))) {
            self.search_loaded(None);
        }
        if let Some(Panel::Shelf(mut s)) = self.panel.take_if(|p| matches!(p, Panel::Shelf(_))) {
            s.search = words.into();
            s.find();
            if !s.hits.hits.is_empty() {
                s.choose(0, false);
                if let Some(l) = s.library.clone().filter(|_| s.from != usize::MAX) {
                    self.preview_hit(&l, s.from, &s.hits.hits[0].item);
                }
            }
            self.panel = Some(Panel::Shelf(s));
        }
    }
}
