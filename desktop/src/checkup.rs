//! A conferência de um .ff: o que ele só cita, as texturas que não aparecem, o que repete o jogo, o que ninguém usa e o
//! que mais ocupa espaço.
use crate::app::{App, Kind, Msg, decimal, file_name};
use crate::edit::{Act, Edit};
use crate::panels::{Panel, header};
use crate::solid::{self, thousands};
use crate::theme;
use crate::views::{icon_color, muted};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::health::{self, Health, Line, Pixels};
use rustyrar_core::library::Library;
use rustyrar_core::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Cited,
    Pixels,
    Repeated,
    Alone,
    All,
}

pub struct Checkup {
    pub archive: PathBuf,
    /// A versão do pacote que foi conferida.
    version: Option<PathBuf>,
    game: Option<Game>,
    health: Health,
    library: Option<Arc<Library>>,
    tab: Tab,
    search: String,
    rows: Vec<usize>,
    chosen: Option<usize>,
    pub focus: bool,
}

/// O que a conferência devolve: o pacote, a versão dele, o jogo e o resultado.
pub struct Checked {
    pub archive: PathBuf,
    pub version: Option<PathBuf>,
    pub game: Option<Game>,
    pub result: Result<(Health, Option<Arc<Library>>), RustyRarError>,
}

fn amount(bytes: u64) -> String {
    let kb = bytes as f64 / 1024.0;
    match kb {
        _ if bytes < 1024 => format!("{bytes} B"),
        _ if kb < 1000.0 => decimal(format!("{kb:.1} KB")),
        _ => decimal(format!("{:.1} MB", kb / 1024.0)),
    }
}

impl Tab {
    fn fits(self, l: &Line) -> bool {
        match self {
            Self::Cited => l.cited,
            Self::Pixels => l.pixels != Pixels::Here,
            Self::Repeated => l.repeated(),
            Self::Alone => l.alone,
            Self::All => !l.cited,
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Cited => tr(
                "O pacote só cita estes itens. O jogo os acha se o pacote que tem o conteúdo estiver carregado no mapa.",
                "The package only mentions these items. The game finds them if the package with their content is loaded in the map.",
            ),
            Self::Pixels => tr("Imagens cujos pixels o jogo pode não achar: elas apareceriam lisas ou sem cor.", "Images whose pixels the game may not find: they would show up plain or colorless."),
            Self::Repeated => tr("O jogo também tem itens com estes nomes. Se o mod não mudou nada neles, são uma cópia.", "The game also has items with these names. If the mod did not change them, they are a copy."),
            Self::Alone => tr("Nenhum item nem texto do pacote cita estes. Um script que monta o nome por partes ainda pode usá-los.", "No item or text in the package mentions these. A script that builds the name from parts may still use them."),
            Self::All => tr("O tamanho de cada item no pacote descompactado, sem contar o que ele usa.", "The size of each item in the unpacked package, without what it uses."),
        }
    }
}

impl Checkup {
    fn filter(&mut self) {
        let needle = self.search.trim().to_lowercase();
        let lines = &self.health.lines;
        self.rows = (0..lines.len()).filter(|&i| self.tab.fits(&lines[i]) && (needle.is_empty() || lines[i].path.to_lowercase().contains(&needle))).collect();
        match self.tab {
            // O que não existe em lugar nenhum vem primeiro.
            Tab::Cited => self.rows.sort_by_key(|&i| !lines[i].missing()),
            Tab::Pixels => self.rows.sort_by_key(|&i| lines[i].pixels != Pixels::Lost),
            _ => self.rows.sort_by_key(|&i| std::cmp::Reverse(lines[i].size)),
        }
        if self.chosen.is_some_and(|c| !self.rows.contains(&c)) {
            self.chosen = None;
        }
    }

    fn homes(&self, l: &Line) -> String {
        let Some(library) = &self.library else { return l.near.clone().unwrap_or_default() };
        let names: Vec<String> = l.game.iter().take(3).map(|&k| file_name(&library.packages[k].path)).chain(l.near.clone()).collect();
        let more = l.game.len().saturating_sub(3);
        if more > 0 { format!("{} +{more}", names.join(", ")) } else { names.join(", ") }
    }

    /// O que dizer de um item nesta aba, e em que cor.
    fn note(&self, l: &Line) -> (String, Option<Color32>) {
        let p = theme::now();
        match self.tab {
            Tab::Cited if l.missing() && self.health.checked => (tr("não existe em nenhum pacote do jogo", "not in any game package").into(), Some(p.danger)),
            Tab::Cited if l.missing() => (String::new(), None),
            Tab::Pixels => match &l.pixels {
                Pixels::Lost => (tr("os pixels não foram achados", "the pixels were not found").into(), Some(p.danger)),
                Pixels::Unread(v) => (t!("só em {}", "only in {}", v.iter().map(|v| format!("{v}.ipak")).collect::<Vec<_>>().join(", ")), Some(p.amber)),
                Pixels::Here => (String::new(), None),
            },
            Tab::Cited | Tab::Repeated => (self.homes(l), None),
            Tab::Alone | Tab::All => (String::new(), None),
        }
    }
}

impl App {
    pub fn open_checkup(&mut self) {
        let Some(archive) = self.doc.as_ref().filter(|_| self.fast_file()).map(|d| d.path.clone()) else {
            self.status = tr("Abra um .ff para conferir.", "Open a .ff to check it.").into();
            return;
        };
        let game = solid::game_of(&archive);
        let place = game.and_then(|g| Some((games::root(g)?, crate::shelf::index(g))));
        self.start(t!("Conferindo {}", "Checking {}", file_name(&archive)), move |tracker, cancel| {
            let version = pending::version(&archive);
            let result = (|| {
                let library = match place {
                    Some((root, index)) => Some(Arc::new(Library::open(&root, index.as_deref(), tracker, cancel)?)),
                    None => None,
                };
                Ok((health::check(&archive, library.as_deref(), tracker, cancel)?, library))
            })();
            Msg::Checked(Box::new(Checked { archive, version, game, result }))
        });
    }

    pub fn checked(&mut self, c: Checked) {
        if self.doc.as_ref().is_none_or(|d| d.path != c.archive) {
            return;
        }
        let (health, library) = match c.result {
            Ok(r) => r,
            Err(e) => return self.stopped(e),
        };
        self.status.clear();
        // Conferir de novo mantém a aba e a busca.
        let (mut tab, search) = match self.panel.take() {
            Some(Panel::Checkup(old)) => (Some(old.tab), old.search),
            _ => (None, String::new()),
        };
        if tab.is_none() {
            tab = [Tab::Pixels, Tab::Cited, Tab::Alone].into_iter().find(|t| health.lines.iter().any(|l| if *t == Tab::Cited { l.missing() } else { t.fits(l) }));
        }
        let mut panel = Checkup { archive: c.archive, version: c.version, game: c.game, health, library, tab: tab.unwrap_or(Tab::All), search, rows: Vec::new(), chosen: None, focus: false };
        panel.filter();
        self.show_panel(Panel::Checkup(panel));
    }

    pub fn checkup(&mut self, ui: &mut egui::Ui, c: &mut Checkup) -> bool {
        let mut again = false;
        let mut close = header(ui, &t!("Conferência de {}", "Check of {}", file_name(&c.archive)), |ui| {
            again = ui.add_enabled(self.job.is_none(), egui::Button::new(tr("Conferir de novo", "Check again"))).clicked();
        });
        let before = c.tab;
        ui.horizontal_wrapped(|ui| {
            for tab in [Tab::Cited, Tab::Pixels, Tab::Repeated, Tab::Alone, Tab::All] {
                let (mut n, mut size) = (0, 0);
                for l in c.health.lines.iter().filter(|l| tab.fits(l)) {
                    n += 1;
                    size += l.size;
                }
                let (n, size) = (thousands(n), amount(size));
                let label = match tab {
                    Tab::Cited => t!("Só citados: {n}", "Only mentioned: {n}"),
                    Tab::Pixels => t!("Texturas com problema: {n}", "Texture problems: {n}"),
                    Tab::Repeated => t!("Iguais em nome aos do jogo: {n} ({size})", "Same name as the game's: {n} ({size})"),
                    Tab::Alone => t!("Talvez sem uso: {n} ({size})", "Maybe unused: {n} ({size})"),
                    Tab::All => t!("Todos: {n} ({size})", "All: {n} ({size})"),
                };
                if (tab != Tab::Repeated || c.health.checked) && ui.selectable_label(c.tab == tab, label).clicked() {
                    c.tab = tab;
                }
            }
        });
        ui.label(muted(c.tab.about()));
        let mut pick = false;
        if !c.health.checked {
            ui.horizontal_wrapped(|ui| {
                ui.label(muted(tr("Sem a pasta do jogo, não dá para dizer o que existe nele.", "Without the game folder, there is no way to tell what the game has.")));
                pick = c.game.is_some() && ui.link(tr("Escolher a pasta do jogo…", "Choose the game folder…")).clicked();
            });
        }
        if pending::version(&c.archive) != c.version {
            ui.horizontal_wrapped(|ui| {
                ui.label(muted(tr("O pacote mudou depois desta conferência.", "The package changed after this check.")));
                again |= ui.link(tr("Conferir de novo", "Check again")).clicked();
            });
        }
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut c.search).hint_text(tr("Filtrar por nome", "Filter by name")).desired_width(260.0));
            if std::mem::take(&mut c.focus) {
                r.request_focus();
            }
            if r.changed() || c.tab != before {
                c.filter();
            }
            self.fix_pixels(ui, c);
        });
        ui.add_space(4.0);
        let mut show = c.chosen.and_then(|i| self.checkup_item(ui, c, i));
        let mut open = None;
        if c.rows.is_empty() {
            ui.centered_and_justified(|ui| ui.label(muted(if c.search.trim().is_empty() { tr("Nada aqui. Está tudo certo.", "Nothing here. All good.") } else { tr("Nada com este nome.", "Nothing with this name.") })));
        } else {
            ui.style_mut().interaction.selectable_labels = false;
            TableBuilder::new(ui)
                .id_salt("conferidos")
                .striped(true)
                .sense(Sense::click())
                .auto_shrink(false)
                .min_scrolled_height(0.0)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::remainder().at_least(180.0).clip(true))
                .column(Column::initial(80.0).at_least(60.0))
                .column(Column::initial(if matches!(c.tab, Tab::Alone | Tab::All) { 10.0 } else { 250.0 }).at_least(10.0).clip(true).resizable(true))
                .body(|body| {
                    body.rows(24.0, c.rows.len(), |mut line| {
                        let i = c.rows[line.index()];
                        let l = &c.health.lines[i];
                        line.set_selected(c.chosen == Some(i));
                        let kind = Kind::of(&l.path);
                        line.col(|ui| {
                            ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                            let (dir, name) = l.path.rsplit_once('/').unwrap_or(("", &l.path));
                            ui.label(name);
                            ui.add(egui::Label::new(muted(dir)).truncate());
                        });
                        line.col(|ui| {
                            ui.label(muted(if l.cited { String::new() } else { amount(l.size) }));
                        });
                        line.col(|ui| {
                            let (text, color) = c.note(l);
                            let text = RichText::new(text).color(color.unwrap_or(theme::now().muted));
                            ui.add(egui::Label::new(text).truncate());
                        });
                        let r = line.response();
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &l.path));
                        if r.double_clicked() {
                            open = Some(i);
                        } else if r.clicked() {
                            show = Some(i);
                        }
                    });
                });
        }
        if let Some(i) = show {
            // Um item da mesma família pode não estar nesta aba.
            if !c.rows.contains(&i) {
                c.search.clear();
                c.tab = if c.health.lines[i].cited { Tab::Cited } else { Tab::All };
                c.filter();
            }
            c.chosen = Some(i);
            let l = &c.health.lines[i];
            // O conteúdo de um item só citado aparece a partir de um pacote que o tem.
            match (&c.library, l.game.first()) {
                (Some(library), Some(&k)) if l.cited => self.preview_from(&library.place(k), &l.path),
                _ => self.preview_from(&c.archive, &l.path),
            }
        }
        if let Some(i) = open {
            let item = c.health.lines[i].path.clone();
            let dir = item.rsplit_once('/').map_or("", |x| x.0).to_owned();
            if c.health.lines[i].cited {
                self.cfg.hide_references = false;
            }
            self.go(dir, Some(&item));
            close = true;
        }
        if again && self.job.is_none() {
            self.open_checkup();
        }
        if let Some(g) = c.game.filter(|_| pick) {
            self.pick_game(g);
        }
        close |= self.panel_escape();
        close
    }

    /// O botão que manda o jogo ler os .ipak que faltam.
    fn fix_pixels(&mut self, ui: &mut egui::Ui, c: &Checkup) {
        if c.tab != Tab::Pixels {
            return;
        }
        let mut left: Vec<&Vec<String>> = c.health.lines.iter().filter_map(|l| match &l.pixels { Pixels::Unread(v) => Some(v), _ => None }).collect();
        // Os menos arquivos possíveis: a cada vez, o que resolve mais imagens.
        let mut paks = BTreeSet::new();
        while !left.is_empty() {
            let names: BTreeSet<&String> = left.iter().copied().flatten().collect();
            let Some(best) = names.into_iter().max_by_key(|n| left.iter().filter(|v| v.contains(n)).count()).cloned() else { break };
            left.retain(|v| !v.contains(&best));
            paks.insert(best);
        }
        if paks.is_empty() {
            return;
        }
        let names = paks.iter().map(|p| format!("{p}.ipak")).collect::<Vec<_>>().join(", ");
        let why = if !self.cfg.edit_mode { Some(tr("Ligue o Modo de edição", "Turn on Edit mode")) } else { None };
        let r = ui.add_enabled(why.is_none() && self.job.is_none(), theme::primary(tr("Corrigir as texturas", "Fix the textures")));
        let r = r.on_hover_text(t!("Acrescenta ao pacote a ordem para o jogo ler {names}. Nada é copiado, e o tamanho dele não muda.", "Adds to the package the order for the game to read {names}. Nothing is copied, and its size does not change."));
        if r.on_disabled_hover_text(why.unwrap_or_default()).clicked() {
            let mut e = Edit::new(Act::Read, names, &c.archive);
            let password = self.doc.as_ref().and_then(|d| d.password.clone());
            e.change = Some(ChangeOptions { archive: c.archive.clone(), read: paks.into_iter().collect(), password, ..Default::default() });
            self.warn(e);
        }
    }

    /// Quem usa o item escolhido e o que ele usa. Devolve outro item em que a pessoa clicou.
    fn checkup_item(&mut self, ui: &mut egui::Ui, c: &Checkup, i: usize) -> Option<usize> {
        let mut show = None;
        let mut bring = None;
        let l = &c.health.lines[i];
        egui::Panel::bottom("conferido").resizable(true).default_size(170.0).size_range(90.0..=360.0).frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() })).show(ui, |ui| {
            ui.set_min_height(ui.available_height());
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if l.cited && !l.game.is_empty() {
                        let why = if !self.cfg.edit_mode { Some(tr("Ligue o Modo de edição", "Turn on Edit mode")) } else { None };
                        let r = ui.add_enabled(why.is_none() && self.job.is_none(), theme::primary(tr("Trazer o conteúdo", "Bring the content")));
                        let r = r.on_hover_text(tr("Copia o item do pacote do jogo, com tudo o que ele usa.", "Copies the item from the game package, with everything it uses."));
                        if r.on_disabled_hover_text(why.unwrap_or_default()).clicked() {
                            bring = l.game.first().copied();
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&l.path).strong()).truncate());
                    });
                });
            });
            egui::ScrollArea::vertical().id_salt("usos").auto_shrink(false).show(ui, |ui| {
                let homes = c.homes(l);
                if !homes.is_empty() {
                    ui.label(muted(t!("No jogo, está em: {homes}", "In the game, found in: {homes}")));
                }
                for (title, list) in [(tr("Usado por", "Used by"), &l.used_by), (tr("Usa", "Uses"), &l.uses)] {
                    if list.is_empty() {
                        if std::ptr::eq(list, &l.used_by) && !l.cited {
                            ui.label(muted(if l.told { tr("Citado nos textos do pacote.", "Mentioned in the package's texts.") } else { tr("Nenhum item do pacote usa este.", "No item in the package uses this one.") }));
                        }
                        continue;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(muted(t!("{title} {}:", "{title} {}:", list.len())));
                        for &k in list.iter().take(40) {
                            if ui.link(&c.health.lines[k].path).clicked() {
                                show = Some(k);
                            }
                        }
                        if list.len() > 40 {
                            ui.label(muted(format!("+{}", list.len() - 40)));
                        }
                    });
                }
            });
        });
        if let Some((library, k)) = c.library.as_ref().zip(bring) {
            self.bring(&c.archive, library.place(k), vec![l.path.clone()]);
        }
        show
    }

    /// Para a captura: a aba, pelo número dela.
    pub fn show_checkup(&mut self, tab: &str) {
        if let Some(Panel::Checkup(c)) = &mut self.panel {
            c.tab = [Tab::Cited, Tab::Pixels, Tab::Repeated, Tab::Alone, Tab::All][tab.parse::<usize>().unwrap_or(0).min(4)];
            c.filter();
            c.chosen = c.rows.first().copied();
        }
    }
}
