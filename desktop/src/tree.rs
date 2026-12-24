//! A pasta carregada em forma de árvore, na barra ao lado: as pastas do disco, os pacotes e as pastas de dentro de cada pacote.
use crate::app::{App, Kind, Row, file_name};
use crate::shelf::Loaded;
use crate::theme;
use crate::views::{icon_color, muted};
use eframe::egui::{self, Align, Color32, Layout, Sense, TextWrapMode, WidgetText, vec2};
use rustyrar_core::ArchiveListing;
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::library::Library;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

const HIGH: f32 = 24.0;
const STEP: f32 = 14.0;

/// Um lugar da árvore: o caminho no disco e, num pacote, a pasta de dentro dele. Sem diferença de maiúsculas.
type Spot = (String, String);

fn spot(path: &Path, inner: &str) -> Spot {
    (path.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase(), inner.to_lowercase())
}

/// Para cada pasta de um pacote, as que estão nela.
type Dirs = BTreeMap<String, Vec<String>>;

fn dirs<'a>(items: impl Iterator<Item = &'a str>) -> Dirs {
    let mut all = BTreeSet::new();
    for item in items {
        let mut at = item;
        while let Some((dir, _)) = at.rsplit_once('/') {
            if dir.is_empty() || !all.insert(dir) {
                break;
            }
            at = dir;
        }
    }
    let mut out = Dirs::new();
    for d in all {
        let (parent, name) = d.rsplit_once('/').unwrap_or(("", d));
        out.entry(parent.to_owned()).or_default().push(name.to_owned());
    }
    out.values_mut().for_each(|v| v.sort_by_cached_key(|n| n.to_lowercase()));
    out
}

/// As pastas do disco dentro desta, para que uma pasta sem arquivos também apareça.
fn folders(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        out.push(e.path());
        folders(&e.path(), out);
    }
}

pub struct Tree {
    root: PathBuf,
    /// O que há em cada pasta do disco: primeiro as pastas, depois os pacotes.
    disk: HashMap<String, Vec<(PathBuf, Kind)>>,
    /// As pastas de dentro de cada pacote já visto.
    inside: HashMap<String, Dirs>,
    /// Pacotes que não puderam ser lidos, e por quê.
    bad: HashMap<String, String>,
    open: HashSet<Spot>,
    /// Onde a pessoa está, para a árvore a acompanhar.
    at: Option<Spot>,
    /// A árvore ainda precisa rolar até onde a pessoa está.
    follow: bool,
    /// Quanto a árvore rolou, e a altura dela.
    view: (f32, f32),
    /// Só alguns arquivos foram carregados: o resto da pasta deles não aparece.
    some: bool,
    hide: bool,
}

struct Line {
    path: PathBuf,
    inner: String,
    name: String,
    kind: Kind,
    depth: usize,
    /// Sem nada dentro, a linha não tem seta.
    parent: bool,
}

fn order(v: &mut [(PathBuf, Kind)]) {
    v.sort_by_cached_key(|(p, k)| (*k != Kind::Folder, *k != Kind::Package, file_name(p).to_lowercase()));
}

impl Tree {
    pub fn new(library: &Library, paths: &[PathBuf]) -> Self {
        let root = library.root.clone();
        let some = !matches!(paths, [one] if one.is_dir());
        let mut kinds: BTreeMap<PathBuf, Kind> = BTreeMap::new();
        let packages = library.packages.iter().filter(|p| !p.is_loose()).map(|p| &p.path).chain(library.unread.iter().map(|u| &u.0));
        kinds.extend(packages.map(|p| (root.join(p), Kind::Package)));
        for (item, _) in library.packages.iter().filter(|p| p.is_loose()).flat_map(|p| p.items()) {
            let kind = Kind::of(item);
            if some || kind == Kind::Package {
                kinds.insert(root.join(item.replace('/', std::path::MAIN_SEPARATOR_STR)), kind);
            }
        }
        let mut all: Vec<PathBuf> = kinds.keys().flat_map(|p| p.ancestors().skip(1).take_while(|a| **a != root && a.starts_with(&root)).map(Path::to_path_buf).collect::<Vec<_>>()).collect();
        paths.iter().filter(|p| p.is_dir()).for_each(|p| folders(p, &mut all));
        kinds.extend(all.into_iter().filter(|d| *d != root).map(|d| (d, Kind::Folder)));
        let mut disk: HashMap<String, Vec<(PathBuf, Kind)>> = HashMap::new();
        for (path, kind) in kinds {
            // Arquivos de discos diferentes não têm uma pasta em comum: cada um aparece direto.
            let parent = if root.as_os_str().is_empty() { Path::new("") } else { path.parent().unwrap_or(&root) };
            disk.entry(spot(parent, "").0).or_default().push((path, kind));
        }
        disk.values_mut().for_each(|v| order(v));
        let bad = library.unread.iter().map(|(p, why)| (spot(&root.join(p), "").0, why.clone())).collect();
        let open = [spot(&root, "")].into();
        Self { root, disk, inside: HashMap::new(), bad, open, at: None, follow: false, view: (0.0, 0.0), some, hide: false }
    }

    /// Fica como estava antes de a pasta ser lida de novo.
    pub fn like(&mut self, old: &Self) {
        if self.root == old.root {
            self.open.extend(old.open.iter().cloned());
            self.at.clone_from(&old.at);
            self.view = old.view;
        }
    }

    fn holds(&self, path: &Path) -> bool {
        let (at, root) = (spot(path, "").0, spot(&self.root, "").0);
        !root.is_empty() && at.strip_prefix(&root).is_some_and(|r| r.is_empty() || r.starts_with('\\'))
    }

    /// Uma pasta do disco foi lida: a árvore mostra o que há nela agora.
    pub fn folder_read(&mut self, dir: &Path, rows: &[Row]) {
        if self.some || !self.holds(dir) {
            return;
        }
        let mut now: Vec<(PathBuf, Kind)> = rows.iter().filter(|r| matches!(r.kind, Kind::Folder | Kind::Package) && !r.name.contains(".codrar-")).map(|r| (PathBuf::from(&r.path), r.kind)).collect();
        order(&mut now);
        self.disk.insert(spot(dir, "").0, now);
    }

    /// Um pacote foi aberto, ou mudou: as pastas dele são as da lista.
    pub fn package_read(&mut self, path: &Path, listing: &ArchiveListing, hide: bool) {
        self.hidden(hide);
        let items = listing.entries.iter().filter(|e| !(hide && e.method.as_deref() == Some("Referência")));
        // Uma pasta vazia conta pelo que estaria nela.
        let names: Vec<String> = items.map(|e| if e.is_dir { format!("{}/", e.path.trim_end_matches('/')) } else { e.path.clone() }).collect();
        self.inside.insert(spot(path, "").0, dirs(names.iter().map(String::as_str)));
    }

    /// Com as referências ocultas, uma pasta que só tem referências também não aparece.
    fn hidden(&mut self, hide: bool) {
        if self.hide != hide {
            self.hide = hide;
            self.inside.clear();
        }
    }

    fn learn(&mut self, path: &Path, library: &Library) {
        let key = spot(path, "").0;
        if self.inside.contains_key(&key) {
            return;
        }
        let package = library.packages.iter().find(|p| !p.is_loose() && spot(&library.root.join(&p.path), "").0 == key);
        let found = package.map(|p| dirs(p.items().filter(|i| !(self.hide && i.1)).map(|i| i.0))).unwrap_or_default();
        self.inside.insert(key, found);
    }

    fn lines(&mut self, library: &Library) -> Vec<Line> {
        let mut out = Vec::new();
        let root = self.root.clone();
        if root.as_os_str().is_empty() {
            self.under_disk(&root, 0, library, &mut out);
        } else {
            out.push(Line { name: file_name(&root), path: root.clone(), inner: String::new(), kind: Kind::Folder, depth: 0, parent: true });
            if self.open.contains(&spot(&root, "")) {
                self.under_disk(&root, 1, library, &mut out);
            }
        }
        out
    }

    fn under_disk(&mut self, dir: &Path, depth: usize, library: &Library, out: &mut Vec<Line>) {
        for (path, kind) in self.disk.get(&spot(dir, "").0).cloned().unwrap_or_default() {
            let at = spot(&path, "");
            let open = self.open.contains(&at);
            if open && kind == Kind::Package {
                self.learn(&path, library);
            }
            let parent = match kind {
                Kind::Folder => self.disk.get(&at.0).is_some_and(|v| !v.is_empty()),
                Kind::Package => !self.bad.contains_key(&at.0) && self.inside.get(&at.0).is_none_or(|d| !d.is_empty()),
                _ => false,
            };
            out.push(Line { name: file_name(&path), path: path.clone(), inner: String::new(), kind, depth, parent });
            match kind {
                Kind::Folder if open => self.under_disk(&path, depth + 1, library, out),
                Kind::Package if open => {
                    if let Some(d) = self.inside.get(&at.0) {
                        self.under_package(d, &path, "", depth + 1, out);
                    }
                }
                _ => {}
            }
        }
    }

    fn under_package(&self, d: &Dirs, path: &Path, dir: &str, depth: usize, out: &mut Vec<Line>) {
        for name in d.get(dir).into_iter().flatten() {
            let inner = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            let open = self.open.contains(&spot(path, &inner));
            out.push(Line { path: path.to_path_buf(), name: name.clone(), kind: Kind::Folder, depth, parent: d.contains_key(&inner), inner: inner.clone() });
            if open {
                self.under_package(d, path, &inner, depth + 1, out);
            }
        }
    }

    /// Abre as pastas que levam até onde a pessoa está.
    fn reach(&mut self, path: &Path, inner: &str) {
        let now = spot(path, inner);
        if self.at.as_ref() == Some(&now) || !self.holds(path) {
            if !self.holds(path) {
                self.at = None;
            }
            return;
        }
        let above: Vec<Spot> = path.ancestors().skip(1).take_while(|a| self.holds(a)).map(|a| spot(a, "")).collect();
        self.open.extend(above);
        if !inner.is_empty() {
            self.open.insert(spot(path, ""));
            for (i, _) in inner.match_indices('/') {
                self.open.insert(spot(path, &inner[..i]));
            }
        }
        self.at = Some(now);
        self.follow = true;
    }

    fn draw(&mut self, ui: &mut egui::Ui, library: &Library, most: f32) -> Option<(PathBuf, String, Kind)> {
        let lines = self.lines(library);
        let mut area = egui::ScrollArea::vertical().id_salt("arvore").max_height(most).auto_shrink([false, true]);
        ui.spacing_mut().item_spacing.y = 0.0;
        if std::mem::take(&mut self.follow) {
            let here = lines.iter().position(|l| self.at.as_ref() == Some(&spot(&l.path, &l.inner)));
            let (from, high) = (self.view.0, self.view.1.max(HIGH));
            if let Some(y) = here.map(|i| i as f32 * HIGH).filter(|y| *y < from || y + HIGH > from + high) {
                area = area.vertical_scroll_offset((y - high / 2.0).max(0.0));
            }
        }
        let mut go = None;
        let shown = area.show_rows(ui, HIGH, lines.len(), |ui, range| {
            for l in &lines[range] {
                let at = spot(&l.path, &l.inner);
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::click());
                let on = self.at.as_ref() == Some(&at);
                let open = self.open.contains(&at);
                let bad = self.bad.get(&at.0);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &l.name));
                let fill = if on { theme::now().select } else if r.hovered() { theme::now().hover } else { Color32::TRANSPARENT };
                ui.painter().rect_filled(rect, 5.0, fill);
                let mut x = rect.left() + 2.0 + l.depth as f32 * STEP;
                if l.parent {
                    let spot = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(16.0, HIGH));
                    let arrow = ui.interact(spot, r.id.with("seta"), Sense::click());
                    let word = if open { t!("Fechar {}", "Collapse {}", l.name) } else { t!("Mostrar {}", "Expand {}", l.name) };
                    arrow.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &word));
                    let mut small = arrow.clone();
                    small.rect = egui::Rect::from_center_size(spot.center(), vec2(9.0, 9.0));
                    egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &small);
                    if arrow.clicked() && !self.open.remove(&at) {
                        self.open.insert(at.clone());
                    }
                }
                x += 18.0;
                let font = egui::TextStyle::Body.resolve(ui.style());
                ui.painter().text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, l.kind.icon(), font.clone(), if bad.is_some() { theme::now().muted } else { icon_color(l.kind) });
                x += 20.0;
                let text = WidgetText::from(l.name.as_str()).into_galley(ui, Some(TextWrapMode::Truncate), rect.right() - x - 4.0, font);
                let cut = text.elided;
                let color = if bad.is_some() { theme::now().muted } else { theme::now().text };
                ui.painter().galley(egui::pos2(x, rect.center().y - text.size().y / 2.0), text, color);
                if r.clicked() {
                    // Um clique mostra o que há ali. Outro, no mesmo lugar, fecha.
                    if on && open && l.depth > 0 {
                        self.open.remove(&at);
                    } else {
                        self.open.insert(at);
                    }
                    go = Some((l.path.clone(), l.inner.clone(), l.kind));
                }
                if let Some(why) = bad {
                    r.on_hover_text(why);
                } else if cut {
                    r.on_hover_text(&l.name);
                }
            }
        });
        self.view = (shown.state.clamped_offset().y, shown.inner_rect.height());
        go
    }
}

impl App {
    /// A pasta em que a pessoa está faz parte da pasta carregada.
    pub fn in_loaded(&self) -> bool {
        self.doc.is_none() && self.loaded.as_ref().is_some_and(|l| l.tree.holds(&self.folder))
    }

    /// Vai para uma pasta do disco, um pacote ou uma pasta de dentro dele.
    pub fn visit(&mut self, path: PathBuf, inner: String, kind: Kind) {
        if self.doc.as_ref().is_some_and(|d| d.path == path) && self.loading.is_none() {
            if self.panel.is_some() {
                self.close_panel();
            }
            return self.go(inner, None);
        }
        match kind {
            Kind::Folder if inner.is_empty() => self.browse(path),
            Kind::Folder => self.open_at_item(path, format!("{inner}/")),
            _ => self.open(path),
        }
    }

    /// A árvore da pasta carregada, com os botões dela.
    pub fn loaded_tree(&mut self, ui: &mut egui::Ui) {
        let Some(mut l) = self.loaded.take() else { return };
        let (mut find, mut again, mut forget) = (false, false, false);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = |ui: &mut egui::Ui, on: bool, icon: &str, word: &str, tip: &str| {
                    let r = ui.add_enabled(on, egui::Button::new(icon).frame_when_inactive(false)).on_hover_text(tip);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, word));
                    r.clicked()
                };
                forget = button(ui, true, "✕", tr("Esquecer a pasta", "Forget the folder"), tr("Esquecer a pasta. Nada muda no disco.", "Forget the folder. Nothing changes on the disk."));
                again = button(ui, self.job.is_none(), "🔄", tr("Ler de novo", "Read again"), tr("Ler de novo, para ver o que mudou na pasta", "Read again, to see what changed in the folder"));
                find = button(ui, true, "🔍", tr("Procurar na pasta inteira", "Search the whole folder"), tr("Procurar em todos os pacotes e arquivos da pasta", "Search all the packages and files in the folder"));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(muted(tr("PASTA CARREGADA", "LOADED FOLDER")).small()).truncate()));
            });
        });
        l.tree.hidden(self.cfg.hide_references);
        match &self.doc {
            Some(d) => l.tree.reach(&d.path, &d.dir),
            None => l.tree.reach(&self.folder, ""),
        }
        // As categorias e os recentes continuam aparecendo, por maior que a pasta seja.
        let most = (ui.available_height() * 0.6).max(HIGH * 5.0);
        let went = ui.scope(|ui| l.tree.draw(ui, &l.library, most)).inner;
        ui.add_space(10.0);
        let paths = l.paths.clone();
        self.loaded = Some(l);
        if let Some((path, inner, kind)) = went {
            self.visit(path, inner, kind);
        }
        if forget {
            self.forget_folder();
        } else if again {
            self.load_folder(paths);
        } else if find {
            self.search_loaded(None);
        }
    }
}

/// Os números que a barra lateral mostra para a pasta inteira.
pub fn total(l: &Loaded) -> usize {
    l.counts.values().sum()
}
