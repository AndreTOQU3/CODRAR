//! A verificação de todos os scripts de um mod, com um clique levando à linha de cada problema.
use crate::app::{App, Kind, Msg, file_name};
use crate::panels::{Panel, header};
use crate::solid::thousands;
use crate::theme;
use crate::tools::GAMES;
use crate::views::{icon_color, muted};
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::scripts::{self, Level, Problem, Report};
use rustyrar_core::*;
use std::path::PathBuf;

pub struct Verify {
    /// O pacote, ou a pasta do disco.
    pub target: PathBuf,
    /// A versão do pacote que foi verificada.
    version: Option<PathBuf>,
    game: Game,
    report: Report,
    tab: Level,
    search: String,
    rows: Vec<Row>,
    chosen: Option<usize>,
    pub focus: bool,
}

/// Uma linha da lista: o script e quantos problemas ele tem, ou um deles.
enum Row {
    Script(usize, usize),
    Problem(usize),
}

/// O que a verificação devolve.
pub struct Verified {
    pub target: PathBuf,
    pub version: Option<PathBuf>,
    pub game: Game,
    pub result: Result<Report, RustyRarError>,
}

fn label(level: Level, n: usize) -> String {
    let n = thousands(n);
    match level {
        Level::Error => t!("Erros: {n}", "Errors: {n}"),
        Level::Warning => t!("Avisos: {n}", "Warnings: {n}"),
        Level::Note => t!("Observações: {n}", "Notes: {n}"),
    }
}

fn about(level: Level) -> &'static str {
    match level {
        Level::Error => tr("O jogo não carrega o script, ou para quando chega nestas linhas.", "The game does not load the script, or stops when it reaches these lines."),
        Level::Warning => tr("Deve estar errado. Uma função nova do Plutonium que o CODRAR ainda não conhece também cai aqui.", "Probably wrong. A new Plutonium function that CODRAR does not know yet also lands here."),
        Level::Note => tr("Muitos mods que funcionam têm isto. Só olhe aqui se algo não estiver funcionando.", "Many mods that work have this. Only look here if something is not working."),
    }
}

fn color(level: Level) -> Color32 {
    let p = theme::now();
    match level {
        Level::Error => p.danger,
        Level::Warning => p.amber,
        Level::Note => p.muted,
    }
}

impl Verify {
    fn count(&self, level: Level) -> usize {
        self.report.problems.iter().filter(|p| p.level == level).count()
    }

    fn filter(&mut self) {
        let needle = self.search.trim().to_lowercase();
        let fits = |p: &Problem| p.level == self.tab && (needle.is_empty() || p.script.contains(&needle) || p.text.to_lowercase().contains(&needle));
        self.rows.clear();
        self.chosen = None;
        let mut head = 0;
        for (i, p) in self.report.problems.iter().enumerate().filter(|(_, p)| fits(p)) {
            if !matches!(self.rows.get(head), Some(Row::Script(k, _)) if self.report.problems[*k].script == p.script) {
                head = self.rows.len();
                self.rows.push(Row::Script(i, 0));
            }
            if let Row::Script(_, n) = &mut self.rows[head] {
                *n += 1;
            }
            self.rows.push(Row::Problem(i));
        }
    }
}

impl App {
    /// Verifica os scripts do pacote aberto e os do mod dele, ou os da pasta em que a pessoa está.
    pub fn verify_scripts(&mut self) {
        let (target, password) = match &self.doc {
            Some(d) => (d.path.clone(), d.password.clone()),
            None => (self.folder.clone(), None),
        };
        let game = self.likely_game();
        self.start(t!("Verificando os scripts de {}", "Checking the scripts of {}", file_name(&target)), move |tracker, cancel| {
            let version = target.is_file().then(|| pending::version(&target)).flatten();
            let result = scripts::check(&target, password.as_deref(), game, tracker, cancel);
            Msg::Verified(Box::new(Verified { target, version, game, result }))
        });
    }

    pub fn verified(&mut self, v: Verified) {
        let here = self.doc.as_ref().map_or(&self.folder, |d| &d.path);
        if *here != v.target {
            return;
        }
        let report = match v.result {
            Ok(r) => r,
            Err(e) => return self.stopped(e),
        };
        self.status.clear();
        // Verificar de novo mantém a aba e a busca.
        let (tab, search) = match self.panel.take() {
            Some(Panel::Verify(old)) => (Some(old.tab), old.search),
            _ => (None, String::new()),
        };
        let first = |l: &Level| report.problems.iter().any(|p| p.level == *l);
        let tab = tab.filter(first).or([Level::Error, Level::Warning].into_iter().find(first)).unwrap_or(Level::Error);
        let mut panel = Verify { target: v.target, version: v.version, game: v.game, report, tab, search, rows: Vec::new(), chosen: None, focus: false };
        panel.filter();
        self.show_panel(Panel::Verify(panel));
    }

    pub fn verify_panel(&mut self, ui: &mut egui::Ui, v: &mut Verify) -> bool {
        let mut again = false;
        let mut close = header(ui, &t!("Scripts de {}", "Scripts of {}", file_name(&v.target)), |ui| {
            again = ui.add_enabled(self.job.is_none(), egui::Button::new(tr("Verificar de novo", "Check again"))).clicked();
        });
        let before = v.tab;
        ui.horizontal_wrapped(|ui| {
            for level in [Level::Error, Level::Warning, Level::Note] {
                if ui.selectable_label(v.tab == level, label(level, v.count(level))).clicked() {
                    v.tab = level;
                }
            }
            let (n, game) = (thousands(v.report.scripts), GAMES.iter().find(|g| g.0 == v.game).map_or("", |g| g.1));
            ui.label(muted(if v.report.scripts == 1 { t!("em 1 script de {game}", "in 1 {game} script") } else { t!("em {n} scripts de {game}", "in {n} {game} scripts") }));
        });
        ui.label(muted(about(v.tab)));
        if !v.report.unread.is_empty() {
            let all = v.report.unread.iter().map(|u| format!("{}: {}", file_name(&u.0), u.1)).collect::<Vec<_>>().join("\n");
            ui.label(RichText::new(t!("Não foi possível ler {} dos arquivos.", "Could not read {} of the files.", v.report.unread.len())).color(theme::now().amber)).on_hover_text(all);
        }
        if v.target.is_file() && pending::version(&v.target) != v.version {
            ui.horizontal_wrapped(|ui| {
                ui.label(muted(tr("O pacote mudou depois desta verificação.", "The package changed after this check.")));
                again |= ui.link(tr("Verificar de novo", "Check again")).clicked();
            });
        }
        let r = ui.add(egui::TextEdit::singleline(&mut v.search).hint_text(tr("Filtrar por script ou função", "Filter by script or function")).desired_width(260.0));
        if std::mem::take(&mut v.focus) {
            r.request_focus();
        }
        if r.changed() || v.tab != before {
            v.filter();
        }
        ui.add_space(4.0);
        let mut open = None;
        // O texto inteiro do problema escolhido, que pode não caber na linha.
        if let Some(Row::Problem(k)) = v.chosen.and_then(|i| v.rows.get(i)) {
            egui::Panel::bottom("problema").resizable(false).show_separator_line(true).frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, bottom: 2, ..Default::default() })).show(ui, |ui| {
                ui.add(egui::Label::new(&v.report.problems[*k].text).wrap().selectable(true));
            });
        }
        if v.rows.is_empty() {
            let text = match () {
                _ if !v.search.trim().is_empty() => tr("Nada com este texto.", "Nothing with this text."),
                _ if v.report.scripts == 0 => tr("Não há scripts .gsc nem .csc aqui.", "There are no .gsc or .csc scripts here."),
                _ => tr("Nada aqui. Está tudo certo.", "Nothing here. All good."),
            };
            ui.centered_and_justified(|ui| ui.label(muted(text)));
        } else {
            ui.style_mut().interaction.selectable_labels = false;
            TableBuilder::new(ui).id_salt("verificados").sense(Sense::click()).auto_shrink(false).min_scrolled_height(0.0).cell_layout(Layout::left_to_right(Align::Center)).column(Column::remainder().clip(true)).body(|body| {
                body.rows(22.0, v.rows.len(), |mut line| {
                    let i = line.index();
                    line.set_selected(v.chosen == Some(i));
                    let (Row::Script(k, _) | Row::Problem(k)) = v.rows[i];
                    let p = &v.report.problems[k];
                    line.col(|ui| match v.rows[i] {
                        Row::Script(_, n) => {
                            let kind = Kind::of(&p.script);
                            ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                            ui.label(RichText::new(&p.script).strong());
                            ui.label(muted(n.to_string()));
                            // Num mod com vários pacotes, em qual deles o script está.
                            if p.place.file != v.target {
                                ui.add(egui::Label::new(muted(file_name(&p.place.file))).truncate());
                            }
                        }
                        Row::Problem(_) => {
                            ui.add_sized([56.0, 20.0], egui::Label::new(RichText::new(p.line.to_string()).monospace().color(color(p.level))));
                            ui.add(egui::Label::new(&p.text).truncate()).on_hover_text(&p.text);
                        }
                    });
                    let r = line.response();
                    let name = if matches!(v.rows[i], Row::Script(..)) { p.script.clone() } else { format!("{}:{}", p.script, p.line) };
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    if r.clicked() {
                        open = Some((i, k));
                    }
                });
            });
        }
        if let Some((i, k)) = open {
            v.chosen = Some(i);
            let p = &v.report.problems[k];
            self.open_at(p.place.file.clone(), p.place.entry.clone(), (p.line, 1), 0);
        }
        if again && self.job.is_none() {
            self.verify_scripts();
        }
        close |= self.panel_escape();
        close
    }
}
