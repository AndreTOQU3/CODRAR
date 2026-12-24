//! As abas do editor: os textos abertos, qual deles aparece, a fila de leitura e o que vem depois de salvar.
use crate::app::{App, Dialog, Kind, file_name};
use crate::editor::Editor;
use crate::find::Find;
use crate::suggest::Scripts;
use crate::theme;
use crate::views::icon_color;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Layout, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::pending;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Os textos abertos, cada um na sua aba.
#[derive(Default)]
pub struct Tabs {
    pub all: Vec<Editor>,
    /// A aba que aparece.
    pub at: usize,
    /// A faixa ainda precisa rolar até ela.
    reveal: bool,
    /// Os textos que ainda vão ser lidos. O primeiro já está sendo.
    pub queue: VecDeque<Reading>,
    /// Por que alguns textos da fila não abriram.
    pub refused: Vec<String>,
    /// As funções dos scripts de cada pacote, ou pasta, com textos abertos.
    pub scripts: Vec<Scripts>,
    /// O que fazer quando os textos com estes números estiverem salvos.
    pub after: Option<(Vec<u64>, After)>,
    /// A barra de localizar e substituir.
    pub find: Find,
    /// O trecho a mostrar quando este texto abrir: o pacote, o item, a linha e a coluna, e quantas letras.
    pub goto: Option<(PathBuf, Option<String>, (usize, usize), usize)>,
    last: u64,
}

/// Um texto que vai ser lido.
pub struct Reading {
    pub file: PathBuf,
    pub entry: Option<String>,
    /// A aba que já mostra este texto.
    pub tab: Option<u64>,
    /// A versão do pacote quando a leitura começou.
    pub version: Option<PathBuf>,
}

/// O que vem depois que a pessoa salva, ou decide não salvar, os textos que mudaram.
#[derive(Clone)]
pub enum After {
    /// Nada: as abas continuam abertas.
    Stay,
    /// Fechar as abas com estes números.
    Close(Vec<u64>),
    Apply,
    Quit,
}

impl Tabs {
    pub fn current(&self) -> Option<&Editor> {
        self.all.get(self.at)
    }

    pub fn get(&self, serial: u64) -> Option<&Editor> {
        self.all.iter().find(|e| e.serial == serial)
    }

    pub fn get_mut(&mut self, serial: u64) -> Option<&mut Editor> {
        self.all.iter_mut().find(|e| e.serial == serial)
    }

    /// A aba em que um texto já está aberto.
    pub fn find(&self, file: &Path, entry: Option<&str>) -> Option<u64> {
        self.all.iter().find(|e| e.entry.as_deref() == entry && e.file.as_os_str().eq_ignore_ascii_case(file)).map(|e| e.serial)
    }

    /// Um número para uma aba nova.
    pub fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// As abas com texto por salvar que este passo envolve.
    pub fn unsaved(&self, after: &After) -> Vec<&Editor> {
        let fits = |e: &Editor| match after {
            After::Close(which) => which.contains(&e.serial),
            // Um arquivo do disco não faz parte de pacote nenhum.
            After::Apply => e.entry.is_some(),
            After::Stay | After::Quit => true,
        };
        self.all.iter().filter(|e| e.changed() && fits(e)).collect()
    }

    /// Mostra uma aba, com o cursor onde ele estava.
    pub fn show(&mut self, serial: u64) {
        let Some(to) = self.all.iter().position(|e| e.serial == serial) else { return };
        if to != self.at {
            self.learn(self.at);
        }
        self.at = to;
        self.all[to].focus();
        self.reveal = true;
    }

    pub fn push(&mut self, e: Editor) {
        let serial = e.serial;
        self.all.push(e);
        self.show(serial);
    }

    /// Fecha abas. No lugar da que aparecia vem a seguinte, ou a anterior se ela era a última.
    pub fn close(&mut self, ctx: &egui::Context, which: &[u64]) {
        for i in 0..self.all.len() {
            if which.contains(&self.all[i].serial) {
                self.all[i].abandon(ctx);
                self.learn(i);
            }
        }
        let next = self.all.iter().skip(self.at).chain(self.all.iter().take(self.at).rev()).map(|e| e.serial).find(|s| !which.contains(s));
        self.all.retain(|e| !which.contains(&e.serial));
        self.at = self.all.iter().position(|e| Some(e.serial) == next).unwrap_or_default();
        self.scripts.retain(|s| self.all.iter().any(|e| e.home() == s.home));
        self.reveal = true;
    }

    /// As funções escritas num texto, mesmo sem salvar, valem para as sugestões dos outros.
    pub fn learn(&mut self, i: usize) {
        let Some(e) = self.all.get(i) else { return };
        if let Some(s) = self.scripts.iter_mut().find(|s| e.client() == Some(s.client) && e.home() == s.home) {
            s.own.learn(&e.path(), &e.text);
        }
    }

    /// O que separa uma aba de outra com o mesmo nome: a pasta dela ou, se ela também for igual, o pacote.
    fn place(&self, i: usize) -> Option<String> {
        let e = &self.all[i];
        let mut same = self.all.iter().enumerate().filter(|(k, o)| *k != i && o.name() == e.name()).map(|x| x.1).peekable();
        same.peek()?;
        Some(if same.any(|o| o.folder() == e.folder()) { file_name(&e.file) } else { e.folder() })
    }
}

impl App {
    /// Segue em frente, ou pergunta antes o que fazer com os textos que não foram salvos.
    pub fn leave_text(&mut self, after: After) {
        let Some(first) = self.tabs.unsaved(&after).first().map(|e| e.serial) else { return self.go_on(after) };
        self.show_tab(first);
        self.dialog = Some(Dialog::Unsaved(after));
    }

    /// Salva os textos que faltam. Os de um mesmo pacote entram juntos, porque cada mudança monta o pacote de novo.
    /// No fim, faz o que a pessoa pediu.
    pub fn save_all(&mut self, after: After) {
        let left = self.tabs.unsaved(&after);
        let Some(first) = left.first() else { return self.go_on(after) };
        let which = left.iter().filter(|e| e.serial == first.serial || !first.alone() && !e.alone() && e.file == first.file).map(|e| e.serial).collect();
        self.save_texts(which, Some(after));
    }

    pub fn go_on(&mut self, after: After) {
        match after {
            After::Stay => {}
            After::Close(which) => {
                self.tabs.close(&self.ctx, &which);
                if let Some(serial) = self.tabs.current().map(|e| e.serial) {
                    self.show_tab(serial);
                }
            }
            After::Apply => self.apply(),
            After::Quit if pending::packages().is_empty() => self.leave(),
            After::Quit => self.ask_apply(true),
        }
    }

    pub fn show_tab(&mut self, serial: u64) {
        self.tabs.show(serial);
        // O preenchimento automático podia estar desligado quando ela foi aberta.
        if self.tabs.get(serial).is_some_and(|e| !self.tabs.scripts.iter().any(|s| e.home() == s.home && e.client() == Some(s.client))) {
            self.read_scripts(serial);
        }
    }

    /// Vai para a aba seguinte, ou para a anterior, dando a volta na ponta.
    pub fn turn_tab(&mut self, back: bool) {
        let n = self.tabs.all.len();
        if n > 0 {
            let to = (self.tabs.at + if back { n - 1 } else { 1 }) % n;
            self.show_tab(self.tabs.all[to].serial);
        }
    }

    /// A faixa de abas, com o botão que fecha todas na ponta.
    pub fn tab_strip(&mut self, ui: &mut egui::Ui) {
        enum Ask {
            Show(u64),
            Save(u64),
            SaveAll,
            Close(Vec<u64>),
        }
        let reveal = std::mem::take(&mut self.tabs.reveal);
        let tabs = &self.tabs;
        let can = self.cfg.edit_mode && self.job.is_none();
        let every = || Ask::Close(tabs.all.iter().map(|e| e.serial).collect());
        let mut ask = None;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let word = tr("Fechar todas as abas", "Close all tabs");
                let r = ui.button("✕").on_hover_text(word);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
                if r.clicked() {
                    ask = Some(every());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal().id_salt("abas").show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (i, e) in tabs.all.iter().enumerate() {
                            let [r, x] = tab(ui, e, i == tabs.at, tabs.place(i).as_deref());
                            if reveal && i == tabs.at {
                                r.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                            }
                            if r.clicked() {
                                ask = Some(Ask::Show(e.serial));
                            }
                            if x.clicked() || r.middle_clicked() || x.middle_clicked() {
                                ask = Some(Ask::Close(vec![e.serial]));
                            }
                            let r = r.on_hover_text(e.address());
                            r.context_menu(|ui| {
                                ui.set_min_width(220.0);
                                let others = tabs.all.iter().map(|o| o.serial).filter(|&s| s != e.serial).collect::<Vec<_>>();
                                for (k, label, keys, on) in [
                                    (0, tr("Salvar", "Save"), "Ctrl+S", can && e.changed()),
                                    (1, tr("Salvar todas", "Save all"), "", can && !tabs.unsaved(&After::Stay).is_empty()),
                                    (2, tr("Fechar", "Close"), "Ctrl+W", true),
                                    (3, tr("Fechar as outras", "Close the others"), "", !others.is_empty()),
                                    (4, tr("Fechar todas", "Close all"), "", true),
                                ] {
                                    if k == 2 {
                                        ui.separator();
                                    }
                                    let mut button = egui::Button::new(label);
                                    if !keys.is_empty() {
                                        button = button.shortcut_text(keys);
                                    }
                                    if ui.add_enabled(on, button).clicked() {
                                        ask = Some(match k {
                                            0 => Ask::Save(e.serial),
                                            1 => Ask::SaveAll,
                                            2 => Ask::Close(vec![e.serial]),
                                            3 => Ask::Close(others.clone()),
                                            _ => every(),
                                        });
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
                });
            });
        });
        match ask {
            Some(Ask::Show(serial)) => self.show_tab(serial),
            Some(Ask::Save(serial)) => self.save_texts(vec![serial], None),
            Some(Ask::SaveAll) => self.save_all(After::Stay),
            Some(Ask::Close(which)) => self.leave_text(After::Close(which)),
            None => {}
        }
    }
}

/// Uma aba: o nome, uma bolinha se falta salvar, e o ✕ dela. Devolve a resposta da aba e a do ✕.
fn tab(ui: &mut egui::Ui, e: &Editor, on: bool, place: Option<&str>) -> [egui::Response; 2] {
    let p = theme::now();
    let line = |text: &str, size: f32, color: Color32, most: f32| {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
        job.wrap = TextWrapping::truncate_at_width(most);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let (kind, name) = (Kind::of(&e.path()), e.name());
    let mut parts = vec![line(kind.icon(), 14.0, icon_color(kind), 30.0), line(&name, 14.0, if on { p.text } else { p.muted }, 210.0)];
    parts.extend(place.map(|t| line(t, 11.5, p.muted, 120.0)));
    let dot = if e.unsaved() { 15.0 } else { 0.0 };
    let width = 9.0 + parts.iter().map(|g| g.size().x + 6.0).sum::<f32>() + dot + 21.0;
    let (rect, r) = ui.allocate_exact_size(vec2(width, 27.0), Sense::click());
    let x = ui.interact(Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(18.0, 18.0)), r.id.with("x"), Sense::click());
    let label = if e.unsaved() { t!("{name}, não salvo", "{name}, not saved") } else { name.clone() };
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, &label));
    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t!("Fechar {name}", "Close {name}")));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let top = CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        painter.rect_filled(rect, top, if on { p.bg } else if r.contains_pointer() { p.hover } else { p.raised });
        if on {
            painter.hline(rect.x_range().shrink(5.0), rect.top() + 1.0, Stroke::new(2.0, p.accent));
        }
        if r.has_focus() {
            painter.rect_stroke(rect, top, Stroke::new(1.0, p.accent), StrokeKind::Inside);
        }
        let mut left = rect.left() + 9.0;
        for g in parts {
            let size = g.size();
            painter.galley(pos2(left, rect.center().y - size.y / 2.0), g, p.text);
            left += size.x + 6.0;
        }
        if e.unsaved() {
            painter.circle_filled(pos2(left + 4.0, rect.center().y), 4.0, p.accent);
        }
        if x.hovered() {
            painter.rect_filled(x.rect, 4.0, p.select);
        }
        painter.text(x.rect.center(), egui::Align2::CENTER_CENTER, "✕", FontId::proportional(11.0), if x.hovered() { p.text } else { p.muted });
    }
    [r, x]
}
