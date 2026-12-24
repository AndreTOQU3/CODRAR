//! O que toma o lugar da lista por um tempo: a busca nos textos, a comparação de dois pacotes, os sons de um .ff, a busca no jogo, a
//! conferência de um mod e a verificação dos scripts dele.
use crate::app::{App, Kind, Msg, Pick, View, decimal, file_name};
use crate::checkup::Checkup;
use crate::edit::{Act, Edit};
use crate::shelf::Shelf;
use crate::theme;
use crate::tools::{volume_field, volume_steps};
use crate::verify::Verify;
use crate::views::{icon_color, muted};
use eframe::egui::{self, Align, Color32, Key, Layout, RichText, Sense, vec2};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::compare::{Change, Compared, Line, compare_packages, compare_texts};
use rustyrar_core::sounds::{self, Sound, Tune};
use rustyrar_core::texts::{self, Hits, Query};
use rustyrar_core::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub enum Panel {
    Finder(Finder),
    Compare(Compare),
    Sounds(SoundList),
    Shelf(Shelf),
    Checkup(Checkup),
    Verify(Verify),
}

impl Panel {
    /// O pacote de que ele fala. A busca no jogo não é de nenhum.
    pub fn archive(&self) -> Option<&Path> {
        match self {
            Self::Finder(f) => Some(&f.archive),
            Self::Compare(c) => Some(&c.archive),
            Self::Sounds(s) => Some(&s.archive),
            Self::Checkup(c) => Some(&c.archive),
            Self::Verify(v) => Some(&v.target),
            Self::Shelf(_) => None,
        }
    }
}

/// A busca dentro dos textos do pacote.
pub struct Finder {
    archive: PathBuf,
    /// A versão do pacote em que a última busca foi feita.
    version: Option<PathBuf>,
    query: Query,
    /// O texto da última busca, e o que ela achou.
    asked: String,
    hits: Option<Hits>,
    rows: Vec<Found>,
    chosen: Option<usize>,
    focus: bool,
}

/// Uma linha dos resultados: o arquivo e quantas vezes o texto aparece nele, ou uma dessas vezes.
enum Found {
    File(usize, usize),
    Hit(usize),
}

pub struct Compare {
    archive: PathBuf,
    other: PathBuf,
    result: Compared,
    filter: Option<Change>,
    search: String,
    focus: bool,
    chosen: Option<String>,
    /// O que mudou no texto escolhido. Sem linhas, ele não é um texto.
    lines: Option<Result<Vec<Option<Line>>, String>>,
}

/// Os sons que um .ff cita.
pub struct SoundList {
    archive: PathBuf,
    version: Option<PathBuf>,
    list: Vec<Sound>,
    reading: bool,
    search: String,
    /// Posições na lista dos que a busca deixa passar.
    shown: Vec<usize>,
    selected: HashSet<usize>,
    anchor: usize,
    form: TuneForm,
    focus: bool,
}

/// Os campos embaixo da lista de sons. Só os que a pessoa mexeu mudam.
#[derive(Default, Clone, PartialEq)]
struct TuneForm {
    volume: [f32; 2],
    near: f32,
    far: f32,
    looping: bool,
    /// Volume, distância e repetição.
    touched: [bool; 3],
}

/// O título do painel, com o botão que volta para a lista.
pub fn header(ui: &mut egui::Ui, title: &str, extra: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let word = tr("Voltar à lista", "Back to the list");
            let r = ui.button("✕").on_hover_text(tr("Voltar à lista (Esc)", "Back to the list (Esc)"));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
            close = r.clicked();
            extra(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(title).strong().size(16.0)).truncate()).on_hover_text(title);
            });
        });
    });
    close
}

impl App {
    pub fn show_panel(&mut self, p: Panel) {
        // Um comando da lista não pode valer para itens que não aparecem.
        self.selected.clear();
        self.panel = Some(p);
    }

    /// Uma ferramenta ainda lê alguma coisa fora da linha da janela.
    pub fn tool_busy(&self) -> bool {
        matches!(&self.dialog, Some(crate::app::Dialog::Tool(f)) if f.busy())
            || self.dialog.is_none() && !self.audio.is_empty()
            || match &self.panel {
                Some(Panel::Sounds(s)) => s.reading || pending::version(&s.archive) != s.version,
                Some(Panel::Compare(c)) => c.chosen.is_some() && c.lines.is_none(),
                _ => false,
            }
    }

    /// Abre uma ferramenta para a captura: o nome dela, ":" e o que ela usa.
    pub fn show_tool(&mut self, what: &str) {
        self.cfg.edit_mode = true;
        let (tool, with) = what.split_once(':').unwrap_or((what, ""));
        match tool {
            "tamanho" => {
                let (w, h) = with.split_once('x').unwrap_or_default();
                let size = vec2(w.parse().unwrap_or(960.0), h.parse().unwrap_or(480.0));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            }
            "novo" => self.new_package(),
            "opcoes" => self.dialog = Some(crate::app::Dialog::Settings { shell: false }),
            "projeto" => self.open_project(Some(with.into())),
            "comparar" => self.compare_with(with.into()),
            "adicionar" => self.sounds_from(with.split('|').map(PathBuf::from).collect()),
            // Um .glb, um .ff, ou um modelo dele: arquivo.ff|xmodel/nome.json
            "modelo" => match with.split_once('|') {
                Some((ff, item)) => self.model_from(ff.into(), Some(item.into()), None),
                None => self.model_file(with.into(), None),
            },
            "trocar" => {
                let name = self.view.as_ref().and_then(|v| crate::solid::model_name(v.request.1.as_deref()?));
                match with.split_once('|') {
                    Some((ff, item)) => self.model_from(ff.into(), Some(item.into()), name),
                    None => self.model_file(with.into(), name),
                }
            }
            // Sem nada depois, a janela que muda a animação. Com um .glb, já com o movimento dele.
            "animacao" => {
                let show = self.view.as_ref().and_then(|v| v.reply.as_ref()).and_then(|r| match &r.content { crate::preview::Content::Anim(s) => Some(s.clone()), _ => None });
                if let Some(s) = show {
                    self.motion_asked(crate::motion::Ask::Edit, &s);
                    if !with.is_empty() {
                        self.motion_from(with.into());
                    }
                }
            }
            "sons" => self.open_sounds(),
            "jogo" => self.open_shelf(),
            "pasta" => self.load_folder(vec![with.into()]),
            "ir" => {
                let (path, inner) = with.split_once('|').unwrap_or((with, ""));
                let kind = if inner.is_empty() { crate::app::Kind::of(path) } else { crate::app::Kind::Folder };
                self.visit(path.into(), inner.into(), kind);
            }
            "tipo" => self.search_loaded(crate::app::Kind::FILTERS.into_iter().find(|k| k.label() == with)),
            "soltar" => self.dropped(with.split('|').map(Into::into).collect()),
            "volume" => {
                if let (Some(v), Ok(gain)) = (&mut self.view, with.parse::<f32>()) {
                    v.gain = gain / 100.0;
                }
            }
            "conferir" => self.open_checkup(),
            "scripts" => self.verify_scripts(),
            "aba" => self.show_checkup(with),
            "procurar" => self.show_shelf(with),
            "som" => {
                if let Some(Panel::Sounds(s)) = &mut self.panel {
                    s.selected.extend(with.split(',').filter_map(|n| n.parse::<usize>().ok()));
                    s.fill();
                }
            }
            "item" => {
                if let Some(Panel::Compare(mut c)) = self.panel.take_if(|p| matches!(p, Panel::Compare(_))) {
                    if let Some(d) = c.result.differences.iter().find(|d| d.path.ends_with(with)).cloned() {
                        self.choose_difference(&mut c, d.path, d.change);
                    }
                    self.panel = Some(Panel::Compare(c));
                }
            }
            "busca" => {
                self.open_finder();
                if let Some(Panel::Finder(mut f)) = self.panel.take_if(|p| matches!(p, Panel::Finder(_))) {
                    f.query.text = with.into();
                    self.search_now(&f);
                    self.panel = Some(Panel::Finder(f));
                }
            }
            "localizar" => self.tabs.find.show(with),
            "nome" => {
                self.selected.extend(self.rows.first().map(|r| r.path.clone()));
                self.rename_item();
            }
            "pacote" => self.rename_opened(),
            "texto" => {
                if let Some(d) = &self.doc {
                    self.open_text(d.path.clone(), Some(with.into()));
                }
            }
            _ => {}
        }
    }

    /// Esc ou ✕: volta para a lista.
    pub fn close_panel(&mut self) {
        self.panel = None;
        texts::close();
    }

    /// Ctrl+F vai para o campo de busca do que está aparecendo.
    pub fn focus_finder(&mut self) {
        match &mut self.panel {
            Some(Panel::Finder(f)) => f.focus = true,
            Some(Panel::Compare(c)) => c.focus = true,
            Some(Panel::Sounds(s)) => s.focus = true,
            Some(Panel::Shelf(s)) => s.focus = true,
            Some(Panel::Checkup(c)) => c.focus = true,
            Some(Panel::Verify(v)) => v.focus = true,
            None => self.focus_search = true,
        }
    }

    pub fn draw_panel(&mut self, ui: &mut egui::Ui) {
        let Some(mut p) = self.panel.take() else { return };
        let close = match &mut p {
            Panel::Finder(f) => self.finder(ui, f),
            Panel::Compare(c) => self.comparison(ui, c),
            Panel::Sounds(s) => self.sound_list(ui, s),
            Panel::Shelf(s) => self.shelf(ui, s),
            Panel::Checkup(c) => self.checkup(ui, c),
            Panel::Verify(v) => self.verify_panel(ui, v),
        };
        // O que foi pedido ali dentro pode ter aberto outro.
        if self.panel.is_none() {
            self.panel = Some(p);
        }
        if close {
            self.close_panel();
        }
    }

    // ---- busca nos textos ----

    pub fn open_finder(&mut self) {
        let Some(d) = &self.doc else {
            self.status = tr("Abra um pacote para buscar nos textos dele.", "Open a package to search its texts.").into();
            return;
        };
        if let Some(Panel::Finder(f)) = &mut self.panel {
            f.focus = true;
            return;
        }
        let archive = d.path.clone();
        // O que está selecionado no editor já entra na busca.
        let text = self.tabs.current().and_then(|e| e.chosen_text(&self.ctx)).unwrap_or_default();
        let query = Query { text, scripts_only: false, ..Default::default() };
        self.show_panel(Panel::Finder(Finder { archive, version: None, query, asked: String::new(), hits: None, rows: Vec::new(), chosen: None, focus: true }));
    }

    fn search_now(&mut self, f: &Finder) {
        let Some(d) = self.doc.as_ref().filter(|_| !f.query.text.is_empty()) else { return };
        let (path, password, query) = (d.path.clone(), d.password.clone(), f.query.clone());
        self.start(t!("Buscando “{}”", "Searching for “{}”", query.text), move |tracker, cancel| {
            let version = pending::version(&path);
            let hits = texts::search(&path, password.as_deref(), &query, tracker, cancel);
            Msg::Found(query.text, version, hits)
        });
    }

    pub fn found(&mut self, text: String, version: Option<PathBuf>, hits: Hits) {
        self.status.clear();
        let Some(Panel::Finder(f)) = &mut self.panel else { return };
        f.rows.clear();
        let mut head = 0;
        for (i, h) in hits.hits.iter().enumerate() {
            if i == 0 || hits.hits[i - 1].path != h.path {
                head = f.rows.len();
                f.rows.push(Found::File(i, 0));
            }
            if let Found::File(_, n) = &mut f.rows[head] {
                *n += 1;
            }
            f.rows.push(Found::Hit(i));
        }
        (f.asked, f.version, f.hits, f.chosen) = (text, version, Some(hits), None);
    }

    fn finder(&mut self, ui: &mut egui::Ui, f: &mut Finder) -> bool {
        let mut close = header(ui, &t!("Buscar nos textos de {}", "Search the texts of {}", file_name(&f.archive)), |_| {});
        let mut go = false;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                go = ui.add_enabled(!f.query.text.is_empty(), theme::primary(tr("Buscar", "Search"))).clicked();
                let r = ui.add_sized([ui.available_width(), 26.0], egui::TextEdit::singleline(&mut f.query.text).hint_text(tr("Texto, função, arma, variável…", "Text, function, weapon, variable…")).align(egui::Align2::LEFT_CENTER));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, tr("Texto a buscar", "Text to search for")));
                if std::mem::take(&mut f.focus) {
                    r.request_focus();
                }
                go |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !f.query.text.is_empty();
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut f.query.match_case, tr("Diferenciar maiúsculas", "Match case"));
            ui.checkbox(&mut f.query.whole_word, tr("Palavra inteira", "Whole word"));
            ui.checkbox(&mut f.query.scripts_only, tr("Só scripts", "Scripts only"));
        });
        if let Some(h) = &f.hits {
            ui.horizontal_wrapped(|ui| {
                let (n, files, text) = (h.hits.len(), h.files, &f.asked);
                let line = match n {
                    0 => t!("Nenhum texto tem “{text}”.", "No text has “{text}”."),
                    1 => t!("“{text}” aparece em 1 linha", "“{text}” appears on 1 line"),
                    _ if h.more => t!("“{text}”: as primeiras {n} linhas", "“{text}”: the first {n} lines"),
                    _ if files == 1 => t!("“{text}” aparece em {n} linhas de 1 arquivo", "“{text}” appears on {n} lines of 1 file"),
                    _ => t!("“{text}” aparece em {n} linhas de {files} arquivos", "“{text}” appears on {n} lines of {files} files"),
                };
                ui.label(muted(line));
                if pending::version(&f.archive) != f.version {
                    ui.label(muted(tr("· O pacote mudou depois desta busca.", "· The package changed after this search.")));
                    if ui.link(tr("Buscar de novo", "Search again")).clicked() {
                        f.query.text.clone_from(&f.asked);
                        go = true;
                    }
                }
            });
        } else {
            ui.label(muted(tr("Procura dentro dos scripts, já descompilados, e dos outros textos do pacote.", "Looks inside the scripts, already decompiled, and the package's other texts.")));
        }
        ui.add_space(4.0);
        let mut open = None;
        if let Some(h) = &f.hits {
            ui.style_mut().interaction.selectable_labels = false;
            TableBuilder::new(ui).id_salt("achados").sense(Sense::click()).auto_shrink(false).min_scrolled_height(0.0).cell_layout(Layout::left_to_right(Align::Center)).column(Column::remainder().clip(true)).body(|body| {
                body.rows(22.0, f.rows.len(), |mut line| {
                    let i = line.index();
                    line.set_selected(f.chosen == Some(i));
                    line.col(|ui| match f.rows[i] {
                        Found::File(k, n) => {
                            let kind = Kind::of(&h.hits[k].path);
                            ui.label(RichText::new(kind.icon()).color(icon_color(kind)));
                            ui.add(egui::Label::new(RichText::new(&h.hits[k].path).strong()).truncate());
                            ui.label(muted(n.to_string()));
                        }
                        Found::Hit(k) => {
                            let hit = &h.hits[k];
                            ui.add_sized([56.0, 20.0], egui::Label::new(muted(hit.line.to_string()).monospace()));
                            ui.add(egui::Label::new(RichText::new(&hit.text).monospace()).truncate());
                        }
                    });
                    let r = line.response();
                    let name = match f.rows[i] {
                        Found::File(k, _) => h.hits[k].path.clone(),
                        Found::Hit(k) => format!("{}:{}", h.hits[k].path, h.hits[k].line),
                    };
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    if r.clicked() {
                        open = Some(i);
                    }
                });
            });
        }
        if let Some((i, h)) = open.zip(f.hits.as_ref()) {
            f.chosen = Some(i);
            let hit = match f.rows[i] {
                Found::File(k, _) | Found::Hit(k) => &h.hits[k],
            };
            self.open_at(f.archive.clone(), Some(hit.path.clone()), (hit.line, hit.column), f.asked.chars().count());
        }
        if go && self.job.is_none() {
            self.search_now(f);
        }
        close |= self.panel_escape();
        close
    }

    /// Esc fora do editor fecha o painel.
    pub fn panel_escape(&self) -> bool {
        let writing = self.tabs.current().is_some_and(|e| e.focused(&self.ctx));
        self.dialog.is_none() && self.job.is_none() && !writing && self.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
    }

    // ---- comparação ----

    /// Escolhe o pacote que será comparado com o aberto.
    pub fn pick_other(&mut self) {
        let Some(d) = &self.doc else { return };
        let (dir, ext) = (self.disk_folder(), d.path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default());
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(tr("Comparar com qual pacote?", "Compare with which package?")).set_directory(dir);
            let path = d.add_filter(format!(".{ext}"), &[ext.as_str()]).add_filter(tr("Todos os arquivos", "All files"), &["*"]).pick_file()?;
            Some(Msg::Picked(Some(Pick::Other(path))))
        });
    }

    pub fn compare_with(&mut self, other: PathBuf) {
        let Some(d) = &self.doc else { return };
        let (archive, password) = (d.path.clone(), d.password.clone());
        self.start(t!("Comparando com {}", "Comparing with {}", file_name(&other)), move |tracker, cancel| {
            let r = compare_packages((&archive, password.as_deref()), (&other, None), tracker, cancel);
            Msg::Compared(archive, other, r)
        });
    }

    pub fn compared(&mut self, archive: PathBuf, other: PathBuf, result: Compared) {
        self.status.clear();
        if self.doc.as_ref().is_some_and(|d| d.path == archive) {
            self.show_panel(Panel::Compare(Compare { archive, other, result, filter: None, search: String::new(), focus: false, chosen: None, lines: None }));
        }
    }

    pub fn lines_read(&mut self, path: &str, lines: Result<Vec<Option<Line>>, String>) {
        if let Some(Panel::Compare(c)) = &mut self.panel {
            if c.chosen.as_deref() == Some(path) {
                c.lines = Some(lines);
            }
        }
    }

    /// Mostra na prévia um item de um pacote que pode não ser o aberto.
    pub fn preview_from(&mut self, archive: &Path, item: &str) {
        self.player.stop();
        let name = format!("{} · {}", item.rsplit('/').next().unwrap_or(item), file_name(archive));
        self.view = Some(View::new(name, (archive.to_path_buf(), Some(item.to_owned()))));
        self.request_preview();
    }

    fn comparison(&mut self, ui: &mut egui::Ui, c: &mut Compare) -> bool {
        let (mine, theirs) = names(&c.archive, &c.other);
        let mut again = false;
        let mut close = header(ui, &t!("{mine} e {theirs}", "{mine} and {theirs}"), |ui| {
            again = ui.button(tr("Outro pacote…", "Another package…")).clicked();
        });
        let count = |k: Change| c.result.differences.iter().filter(|d| d.change == k).count();
        ui.horizontal_wrapped(|ui| {
            let all = c.result.differences.len();
            for (k, label) in [
                (None, t!("Diferenças: {all}", "Differences: {all}")),
                (Some(Change::Changed), t!("Mudaram: {}", "Changed: {}", count(Change::Changed))),
                (Some(Change::Left), t!("Só em {mine}: {}", "Only in {mine}: {}", count(Change::Left))),
                (Some(Change::Right), t!("Só em {theirs}: {}", "Only in {theirs}: {}", count(Change::Right))),
            ] {
                if ui.selectable_label(c.filter == k, label).clicked() {
                    c.filter = k;
                }
            }
            ui.label(muted(t!("Iguais: {}", "Equal: {}", c.result.same)));
            let r = ui.add(egui::TextEdit::singleline(&mut c.search).hint_text(tr("Filtrar por nome", "Filter by name")).desired_width(150.0));
            if std::mem::take(&mut c.focus) {
                r.request_focus();
            }
        });
        if c.result.differences.is_empty() {
            ui.centered_and_justified(|ui| ui.label(muted(tr("Os dois pacotes têm os mesmos itens, com o mesmo conteúdo.", "Both packages have the same items, with the same content."))));
        }
        let mut show = None;
        if let Some(item) = c.chosen.clone() {
            let change = c.result.differences.iter().find(|d| d.path == item).map(|d| d.change);
            // Sempre sobra lugar para algumas linhas da lista.
            let most = (ui.available_height() - 80.0).max(110.0);
            egui::Panel::bottom("diferencas").resizable(true).default_size(260.0_f32.min(most)).size_range(110.0..=most).frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() })).show(ui, |ui| {
                // A altura não muda enquanto as linhas ainda não chegaram.
                ui.set_min_height(ui.available_height());
                ui.add(egui::Label::new(RichText::new(&item).strong()).truncate());
                if change == Some(Change::Changed) {
                    ui.horizontal_wrapped(|ui| {
                        for (path, name) in [(&c.archive, &mine), (&c.other, &theirs)] {
                            if ui.button(t!("Ver o de {name}", "Show the one in {name}")).clicked() {
                                show = Some((path.clone(), item.clone()));
                            }
                        }
                        let p = theme::now();
                        ui.label(RichText::new(t!("− só em {mine}", "− only in {mine}")).color(p.danger));
                        ui.label(RichText::new(t!("+ só em {theirs}", "+ only in {theirs}")).color(p.green));
                    });
                }
                match &c.lines {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(muted(tr("Comparando…", "Comparing…")));
                        });
                    }
                    Some(Ok(lines)) => diff(ui, lines),
                    Some(Err(why)) => {
                        ui.label(muted(why));
                    }
                }
            });
        }
        let needle = c.search.trim().to_lowercase();
        let rows: Vec<&compare::Difference> = c.result.differences.iter().filter(|d| c.filter.is_none_or(|f| f == d.change) && (needle.is_empty() || d.path.to_lowercase().contains(&needle))).collect();
        let mut chosen = None;
        ui.style_mut().interaction.selectable_labels = false;
        TableBuilder::new(ui)
            .id_salt("comparados")
            .striped(true)
            .sense(Sense::click())
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(160.0).clip(true))
            .column(Column::initial(200.0).at_least(90.0).clip(true).resizable(true))
            .body(|body| {
                body.rows(24.0, rows.len(), |mut line| {
                    let d = rows[line.index()];
                    line.set_selected(c.chosen.as_deref() == Some(&d.path));
                    let p = theme::now();
                    let (mark, color, note) = match d.change {
                        Change::Changed => ("≠", p.amber, tr("Conteúdo diferente", "Different content").to_owned()),
                        Change::Left => ("−", p.danger, t!("Só em {mine}", "Only in {mine}")),
                        Change::Right => ("+", p.green, t!("Só em {theirs}", "Only in {theirs}")),
                    };
                    line.col(|ui| {
                        ui.add_sized([20.0, 20.0], egui::Label::new(RichText::new(mark).color(color).strong()));
                        ui.add(egui::Label::new(&d.path).truncate());
                    });
                    line.col(|ui| {
                        ui.add(egui::Label::new(muted(note)).truncate());
                    });
                    let r = line.response();
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &d.path));
                    if r.clicked() {
                        chosen = Some((d.path.clone(), d.change));
                    }
                });
            });
        if let Some((path, change)) = chosen {
            self.choose_difference(c, path, change);
        }
        if let Some((archive, item)) = show {
            self.preview_from(&archive, &item);
        }
        if again {
            self.pick_other();
        }
        close |= self.panel_escape();
        close
    }

    fn choose_difference(&mut self, c: &mut Compare, path: String, change: Change) {
        let (a, b) = (c.archive.clone(), c.other.clone());
        self.preview_from(if change == Change::Right { &b } else { &a }, &path);
        c.chosen = Some(path.clone());
        c.lines = None;
        if change != Change::Changed {
            c.lines = Some(Err(tr("O conteúdo aparece na prévia, ao lado.", "The content is shown in the preview, on the side.").into()));
            return;
        }
        let password = self.doc.as_ref().and_then(|d| d.password.clone());
        self.spawn(move || {
            let read = |archive: &Path, password: Option<&str>| texts::one(archive, &path, password).map_err(|e| crate::app::sentence(&e.to_string()));
            let lines = read(&a, password.as_deref()).and_then(|x| Ok((x, read(&b, None)?))).and_then(|pair| match pair {
                (Some(x), Some(y)) if x == y => Err(tr("O texto é o mesmo nos dois. O que muda são dados que o jogo guarda junto dele.", "The text is the same in both. What differs is data the game keeps with it.").into()),
                (Some(x), Some(y)) => Ok(compare_texts(&x, &y, 3)),
                _ => Err(tr("Este item não é um texto. Use os botões para ver cada um na prévia, ao lado.", "This item is not text. Use the buttons to see each one in the preview, on the side.").into()),
            });
            Msg::Lines(path, lines)
        });
    }

    // ---- sons do pacote ----

    pub fn open_sounds(&mut self) {
        let Some(d) = self.doc.as_ref().filter(|_| self.fast_file()) else {
            self.status = tr("Abra um .ff para ver os sons dele.", "Open a .ff to see its sounds.").into();
            return;
        };
        let archive = d.path.clone();
        self.show_panel(Panel::Sounds(SoundList { archive, version: None, list: Vec::new(), reading: false, search: String::new(), shown: Vec::new(), selected: HashSet::new(), anchor: 0, form: TuneForm::default(), focus: false }));
        if let Some(Panel::Sounds(s)) = &mut self.panel {
            read_sounds(s, &self.tx, &self.ctx);
        }
    }

    pub fn sounds_read(&mut self, archive: &Path, version: Option<PathBuf>, r: Result<Vec<Sound>, RustyRarError>) {
        let Some(Panel::Sounds(s)) = self.panel.as_mut().filter(|p| p.archive() == Some(archive)) else { return };
        s.reading = false;
        s.version = version;
        match r {
            Ok(list) => {
                // Depois de uma mudança, os mesmos sons continuam escolhidos.
                let chosen: HashSet<([usize; 3], String)> = s.selected.iter().filter_map(|&i| s.list.get(i)).map(|x| (x.at, x.name.clone())).collect();
                s.selected = list.iter().enumerate().filter(|(_, x)| chosen.contains(&(x.at, x.name.clone()))).map(|x| x.0).collect();
                s.list = list;
                s.filter();
                s.fill();
            }
            Err(e) => {
                self.panel = None;
                self.dialog = Some(crate::app::Dialog::Error(crate::app::sentence(&e.to_string())));
            }
        }
    }

    fn sound_list(&mut self, ui: &mut egui::Ui, s: &mut SoundList) -> bool {
        if !s.reading && self.job.is_none() && self.loading.is_none() && pending::version(&s.archive) != s.version {
            read_sounds(s, &self.tx, &self.ctx);
        }
        let mut add = false;
        let mode = self.cfg.edit_mode;
        let tip = tr("Ligue o Modo de edição", "Turn on Edit mode");
        let mut close = header(ui, &t!("Sons de {}", "Sounds of {}", file_name(&s.archive)), |ui| {
            add = ui.add_enabled(mode && self.job.is_none(), egui::Button::new(tr("Adicionar sons…", "Add sounds…"))).on_disabled_hover_text(tip).clicked();
        });
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut s.search).hint_text(tr("Filtrar por nome ou arquivo", "Filter by name or file")).desired_width(260.0));
            if std::mem::take(&mut s.focus) {
                r.request_focus();
            }
            if r.changed() {
                s.filter();
            }
            if s.reading {
                ui.spinner();
            } else {
                ui.label(muted(t!("{} de {} sons", "{} of {} sounds", s.shown.len(), s.list.len())));
            }
        });
        if s.list.is_empty() {
            let text = if s.reading { tr("Lendo os sons…", "Reading the sounds…") } else { tr("Este .ff não tem sons. Você pode adicionar os seus.", "This .ff has no sounds. You can add your own.") };
            ui.centered_and_justified(|ui| ui.label(muted(text)));
        } else {
            self.tune_form(ui, s);
            self.sound_table(ui, s);
        }
        if add {
            self.pick_sounds();
        }
        close |= self.panel_escape();
        close
    }

    fn sound_table(&self, ui: &mut egui::Ui, s: &mut SoundList) {
        let mut clicked = None;
        ui.style_mut().interaction.selectable_labels = false;
        let table = TableBuilder::new(ui)
            .id_salt("sons")
            .striped(true)
            .sense(Sense::click())
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(140.0).clip(true))
            .column(Column::initial(120.0).at_least(60.0).clip(true).resizable(true))
            .column(Column::initial(34.0))
            .column(Column::initial(96.0).at_least(50.0).resizable(true))
            .column(Column::initial(110.0).at_least(50.0).resizable(true))
            .column(Column::initial(56.0));
        table
            .header(24.0, |mut h| {
                for title in [tr("Nome", "Name"), tr("Arquivo", "File"), "", "Volume", tr("Distância", "Distance"), tr("Repete", "Loops")] {
                    h.col(|ui| {
                        ui.label(muted(title));
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, s.shown.len(), |mut line| {
                    let i = s.shown[line.index()];
                    let x = &s.list[i];
                    line.set_selected(s.selected.contains(&i));
                    line.col(|ui| {
                        ui.add(egui::Label::new(&x.name).truncate());
                    });
                    line.col(|ui| {
                        ui.add(egui::Label::new(muted(x.file.rsplit(['/', '\\']).next().unwrap_or(&x.file))).truncate()).on_hover_text(format!("{}\n{}", x.file, x.bank));
                    });
                    line.col(|ui| {
                        ui.label(muted(if x.placed { "3D" } else { "2D" }));
                    });
                    line.col(|ui| {
                        ui.label(muted(span(x.volume.map(|v| v * 100.0), "%")));
                    });
                    line.col(|ui| {
                        let text = if x.placed { t!("{} a {}", "{} to {}", x.near.round(), x.far.round()) } else { "—".into() };
                        ui.label(muted(text));
                    });
                    line.col(|ui| {
                        ui.label(muted(if x.looping { tr("Sim", "Yes") } else { "" }));
                    });
                    let r = line.response();
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &x.name));
                    if r.clicked() {
                        clicked = Some(line.index());
                    }
                });
            });
        if let Some(row) = clicked {
            let m = ui.input(|i| i.modifiers);
            let i = s.shown[row];
            if m.shift {
                let (a, b) = (s.anchor.min(row), s.anchor.max(row));
                if !m.command {
                    s.selected.clear();
                }
                s.selected.extend(&s.shown[a..=b.min(s.shown.len() - 1)]);
            } else {
                if !m.command {
                    s.selected.clear();
                }
                if !s.selected.remove(&i) {
                    s.selected.insert(i);
                }
                s.anchor = row;
            }
            s.fill();
        }
    }

    /// Os campos do som escolhido, ou dos vários escolhidos.
    fn tune_form(&mut self, ui: &mut egui::Ui, s: &mut SoundList) {
        let can = self.cfg.edit_mode && self.job.is_none();
        let mut save = false;
        egui::Panel::bottom("ajustes").resizable(false).frame(egui::Frame::new().inner_margin(egui::Margin { top: 8, ..Default::default() })).show(ui, |ui| {
            let chosen: Vec<&Sound> = s.list.iter().enumerate().filter(|x| s.selected.contains(&x.0)).map(|x| x.1).collect();
            let Some(first) = chosen.first() else {
                ui.label(muted(tr("Escolha um som para mudar volume, distância e repetição. Com Ctrl ou Shift, escolha vários.", "Choose a sound to change volume, distance and looping. Use Ctrl or Shift to choose several.")));
                return;
            };
            let several = chosen.len() > 1;
            let title = if several { t!("{} sons escolhidos", "{} sounds chosen", chosen.len()) } else { first.name.clone() };
            ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
            let f = &mut s.form;
            let same = |g: &dyn Fn(&Sound) -> [f32; 2]| chosen.iter().all(|x| g(x) == g(first));
            let mixed = |ui: &mut egui::Ui, differ: bool, touched: bool| {
                if differ && !touched {
                    ui.label(muted(tr("(valores diferentes)", "(different values)")).small());
                }
            };
            ui.add_enabled_ui(can, |ui| {
                ui.spacing_mut().interact_size.y = 28.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(muted("Volume"));
                    let one = f.volume[0] == f.volume[1];
                    if volume_field(ui, &mut f.volume[0]) {
                        f.touched[0] = true;
                        if one {
                            f.volume[1] = f.volume[0];
                        }
                        f.volume[1] = f.volume[1].max(f.volume[0]);
                    }
                    ui.label(muted(tr("a", "to")));
                    if volume_field(ui, &mut f.volume[1]) {
                        f.touched[0] = true;
                        f.volume[0] = f.volume[0].min(f.volume[1]);
                    }
                    if let Some(v) = volume_steps(ui, f.volume[1]) {
                        // Os dois mudam juntos, na mesma proporção.
                        f.volume = if f.volume[1] > 0.0 { [f.volume[0] * v / f.volume[1], v] } else { [v; 2] };
                        f.touched[0] = true;
                    }
                    mixed(ui, !same(&|x| x.volume), f.touched[0]);
                    ui.add_space(10.0);
                    let placed = chosen.iter().any(|x| x.placed);
                    ui.add_enabled_ui(placed, |ui| {
                        ui.label(muted(tr("Cheio até", "Full up to"))).on_hover_text(tr("Até esta distância, o som é ouvido no volume cheio.", "Up to this distance, the sound is heard at full volume."));
                        f.touched[1] |= ui.add(egui::DragValue::new(&mut f.near).range(0.0..=60000.0).speed(10.0).max_decimals(0)).changed();
                        f.far = f.far.max(f.near + 1.0);
                        ui.label(muted(tr("some em", "gone at"))).on_hover_text(tr("A partir desta distância, o som não é mais ouvido.", "From this distance on, the sound is no longer heard."));
                        let least = f.near + 1.0;
                        f.touched[1] |= ui.add(egui::DragValue::new(&mut f.far).range(least..=65000.0).speed(10.0).max_decimals(0)).changed();
                    });
                    mixed(ui, !same(&|x| [x.near, x.far]), f.touched[1]);
                    ui.add_space(10.0);
                    f.touched[2] |= ui.checkbox(&mut f.looping, tr("Repetir", "Loop")).changed();
                    mixed(ui, chosen.iter().any(|x| x.looping != first.looping), f.touched[2]);
                });
            });
            ui.horizontal(|ui| {
                let ready = can && f.touched.contains(&true);
                let tip = if self.cfg.edit_mode { tr("Mude algum valor primeiro", "Change a value first") } else { tr("Ligue o Modo de edição", "Turn on Edit mode") };
                save = ui.add_enabled(ready, theme::primary(tr("Guardar mudanças", "Save changes"))).on_disabled_hover_text(tip).clicked();
                if f.volume[1] > 1.0 {
                    ui.label(muted(tr("Acima de 100%, o próprio áudio é amplificado.", "Above 100%, the audio itself is amplified.")).small());
                }
                if f.volume[0] != f.volume[1] {
                    ui.label(muted(tr("O jogo sorteia um volume entre os dois.", "The game picks a volume between the two.")).small());
                }
            });
        });
        if save {
            let f = &s.form;
            let mut chosen: Vec<usize> = s.selected.iter().copied().collect();
            chosen.sort_unstable();
            let tunes: Vec<Tune> = chosen
                .iter()
                .map(|&i| &s.list[i])
                .map(|x| Tune {
                    at: x.at,
                    name: x.name.clone(),
                    volume: f.touched[0].then_some(f.volume),
                    // Um som 2D não usa a distância.
                    distance: (f.touched[1] && x.placed).then_some([f.near, f.far]),
                    looping: f.touched[2].then_some(f.looping),
                })
                .filter(|t| t.volume.is_some() || t.distance.is_some() || t.looping.is_some())
                .collect();
            if tunes.is_empty() {
                return;
            }
            let what = if tunes.len() == 1 { tunes[0].name.clone() } else { t!("{} sons", "{} sounds", tunes.len()) };
            let mut e = Edit::new(Act::Tune, what, &s.archive);
            let password = self.doc.as_ref().and_then(|d| d.password.clone());
            e.change = Some(ChangeOptions { archive: s.archive.clone(), tunes, password, ..Default::default() });
            self.warn(e);
        }
    }
}

/// Lê a lista de sons fora da linha da janela.
fn read_sounds(s: &mut SoundList, tx: &std::sync::mpsc::Sender<Msg>, ctx: &egui::Context) {
    s.reading = true;
    let (archive, tx, ctx) = (s.archive.clone(), tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let version = pending::version(&archive);
        let r = sounds::list(&archive);
        let _ = tx.send(Msg::Sounds(archive, version, r));
        ctx.request_repaint();
    });
}

impl SoundList {
    fn filter(&mut self) {
        let needle = self.search.trim().to_lowercase();
        self.shown = self.list.iter().enumerate().filter(|(_, x)| needle.is_empty() || x.name.to_lowercase().contains(&needle) || x.file.to_lowercase().contains(&needle)).map(|x| x.0).collect();
        // Um som que não aparece não pode mudar sem a pessoa ver.
        let shown: HashSet<usize> = self.shown.iter().copied().collect();
        self.selected.retain(|i| shown.contains(i));
        self.anchor = self.anchor.min(self.shown.len().saturating_sub(1));
        self.fill();
    }

    /// Os campos passam a mostrar o primeiro som escolhido.
    fn fill(&mut self) {
        if let Some(x) = self.selected.iter().min().and_then(|&i| self.list.get(i)) {
            self.form = TuneForm { volume: x.volume, near: x.near, far: x.far, looping: x.looping, touched: [false; 3] };
        }
    }
}

/// "30%" ou "20 a 30%".
fn span([a, b]: [f32; 2], unit: &str) -> String {
    let shown = |v: f32| decimal(format!("{}", (v * 10.0).round() / 10.0));
    if shown(a) == shown(b) { format!("{}{unit}", shown(a)) } else { t!("{} a {}{unit}", "{} to {}{unit}", shown(a), shown(b)) }
}

/// Os nomes de dois pacotes. Se forem iguais, a pasta de cada um vem junto.
fn names(a: &Path, b: &Path) -> (String, String) {
    let (x, y) = (file_name(a), file_name(b));
    if !x.eq_ignore_ascii_case(&y) {
        return (x, y);
    }
    let with = |p: &Path, name: String| p.parent().map_or(name.clone(), |d| format!("{}\\{name}", file_name(d)));
    (with(a, x), with(b, y))
}

/// As linhas que mudaram, com algumas das iguais em volta.
fn diff(ui: &mut egui::Ui, lines: &[Option<Line>]) {
    let p = theme::now();
    let font = egui::FontId::monospace(13.0);
    let height = 18.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::both().id_salt("linhas").auto_shrink(false).show_rows(ui, height, lines.len(), |ui, rows| {
        for line in &lines[rows] {
            let (mark, text, color, fill) = match line {
                None => (" ", "⋯", p.muted, Color32::TRANSPARENT),
                Some(l) => match (l.left, l.right) {
                    (Some(_), None) => ("−", l.text.as_str(), p.text, p.danger.gamma_multiply(0.18)),
                    (None, Some(_)) => ("+", l.text.as_str(), p.text, p.green.gamma_multiply(0.18)),
                    _ => (" ", l.text.as_str(), p.muted, Color32::TRANSPARENT),
                },
            };
            let number = |n: Option<usize>| n.map_or(String::new(), |n| n.to_string());
            let (left, right) = line.as_ref().map_or_else(Default::default, |l| (number(l.left), number(l.right)));
            let full = format!("{left:>5} {right:>5} {mark} {}", text.replace('\t', "    "));
            let galley = ui.painter().layout_no_wrap(full, font.clone(), color);
            let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x.max(ui.available_width()), height), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, fill);
            ui.painter().galley(rect.left_top() + vec2(4.0, 1.0), galley, color);
        }
    });
}
