//! Desenho da janela.
use crate::app::{App, Channels, Dialog, Kind, Msg, NewArchive, Pick, Place, Row, Sort, Task, Waiting, decimal, file_name, human};
use crate::band::Grid;
use crate::config::{Config, Language, Scripts};
use crate::edit::{Act, Next, named};
use crate::editor;
use crate::tabs::After;
use crate::panels::Panel;
use crate::preview::Content;
use crate::theme::Theme;
use crate::tools::volume_steps;
use crate::{drag, shell, solid, theme};
use eframe::egui::{self, Align, Color32, Key, Layout, Modifiers, RichText, Sense, Stroke, vec2};
use egui_extras::{Column, TableBuilder};
use rustyrar_core::cod::{lang::{self, tr}, t};
use rustyrar_core::{ArchiveFormat, CompressionLevel, Existing, ExtractTarget, pending};
use std::path::PathBuf;
use std::time::Duration;

const FORMATS: [ArchiveFormat; 5] = [ArchiveFormat::Zip, ArchiveFormat::SevenZ, ArchiveFormat::Tar, ArchiveFormat::TarGz, ArchiveFormat::TarZst];

fn levels() -> [(CompressionLevel, &'static str); 4] {
    [
        (CompressionLevel::Store, tr("Sem compressão", "Store only")),
        (CompressionLevel::Fast, tr("Rápida", "Fast")),
        (CompressionLevel::Normal, "Normal"),
        (CompressionLevel::Maximum, tr("Máxima", "Maximum")),
    ]
}

fn clock(d: Duration) -> String {
    let t = d.as_secs();
    decimal(format!("{}:{:02}.{}", t / 60, t % 60, d.subsec_millis() / 100))
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(theme::now().muted)
}

/// O nome de um botão que abre um menu.
pub fn menu_label(text: &str) -> String {
    format!("{text} ⏷")
}

/// O submenu Criar, com os tipos de texto. Devolve a extensão escolhida, vazia para outro tipo.
fn create_menu(ui: &mut egui::Ui, why: Option<&str>) -> Option<&'static str> {
    let mut chosen = None;
    ui.add_enabled_ui(why.is_none(), |ui| {
        let r = ui.menu_button(tr("Criar", "Create"), |ui| {
            // Duas colunas, para caber também numa janela baixa.
            let half = editor::TYPES.len().div_ceil(2);
            ui.horizontal_top(|ui| {
                for (i, column) in editor::TYPES.chunks(half).enumerate() {
                    ui.vertical(|ui| {
                        ui.set_width(205.0);
                        for (ext, pt, en) in column {
                            if ui.add(egui::Button::new(ext.to_uppercase()).shortcut_text(tr(pt, en)).min_size(vec2(205.0, 0.0))).clicked() {
                                chosen = Some(*ext);
                            }
                        }
                        if i == 1 && ui.add(egui::Button::new(tr("Outro tipo…", "Another type…")).min_size(vec2(205.0, 0.0))).clicked() {
                            chosen = Some("");
                        }
                    });
                }
            });
            if chosen.is_some() {
                ui.close();
            }
        });
        r.response.on_disabled_hover_text(why.unwrap_or_default());
    });
    chosen
}

pub fn icon_color(k: Kind) -> Color32 {
    match k {
        Kind::Folder => theme::now().folder,
        Kind::Package => theme::now().amber,
        Kind::Image => theme::now().cyan,
        Kind::Audio => theme::now().pink,
        Kind::Script => theme::now().green,
        _ => theme::now().muted,
    }
}

/// Uma linha da barra lateral: o ícone, o nome e quantos itens há. Devolve se foi clicada.
fn category(ui: &mut egui::Ui, on: bool, kind: Option<Kind>, label: &str, n: usize) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    let fill = if on { theme::now().select } else if r.hovered() { theme::now().hover } else { Color32::TRANSPARENT };
    let p = ui.painter();
    p.rect_filled(rect, 6.0, fill);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mid = rect.center().y;
    if let Some(k) = kind {
        p.text(egui::pos2(rect.left() + 8.0, mid), egui::Align2::LEFT_CENTER, k.icon(), font.clone(), icon_color(k));
    }
    p.text(egui::pos2(rect.left() + 30.0, mid), egui::Align2::LEFT_CENTER, label, font.clone(), theme::now().text);
    p.text(egui::pos2(rect.right() - 8.0, mid), egui::Align2::RIGHT_CENTER, n, font, theme::now().muted);
    r.clicked()
}

impl App {
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.shortcuts();
        self.waiting_audio();
        let files: Vec<PathBuf> = self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        self.dropped(files);
        let bar = egui::Frame::new().fill(theme::now().raised).inner_margin(egui::Margin::symmetric(10, 8));
        egui::Panel::top("ferramentas").frame(bar).show(ui, |ui| self.toolbar(ui));
        let waiting = pending::packages();
        if !waiting.is_empty() {
            let bar = egui::Frame::new().fill(theme::now().hover).inner_margin(egui::Margin::symmetric(10, 6));
            egui::Panel::top("pendentes").frame(bar).show(ui, |ui| self.apply_bar(ui, &waiting));
        }
        let low = egui::Frame::new().fill(theme::now().bg).inner_margin(egui::Margin::symmetric(10, 5));
        egui::Panel::bottom("estado").frame(low).show(ui, |ui| self.status_bar(ui));
        self.text_panel(ui);
        let side = egui::Frame::new().fill(theme::now().panel).inner_margin(10);
        // A árvore da pasta carregada pede mais largura.
        let (id, wide) = if self.loaded.is_some() && ui.available_width() > 1100.0 { ("pastas", 270.0) } else { ("categorias", 200.0) };
        egui::Panel::left(id).frame(side).default_size(wide).size_range(150.0..=560.0).show(ui, |ui| {
            self.loaded_tree(ui);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.sidebar(ui));
        });
        // A busca abre os textos no editor, e a lista de sons precisa da largura toda.
        if !matches!(self.panel, Some(Panel::Finder(_) | Panel::Sounds(_))) {
            egui::Panel::right("previa").frame(side).default_size(400.0).size_range(260.0..=900.0).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                self.preview_pane(ui);
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::now().bg).inner_margin(8)).show(ui, |ui| if self.panel.is_some() { self.draw_panel(ui) } else { self.list(ui) });
        self.dialogs();
        self.job_window();
        self.hovering();
    }

    fn shortcuts(&mut self) {
        if self.dialog.is_some() || self.job.is_some() {
            return;
        }
        let ctx = self.ctx.clone();
        let hit = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        // Ctrl+Shift+O vem antes, porque Ctrl+O também aceitaria.
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::O) {
            return self.pick_folder();
        }
        if hit(Modifiers::COMMAND, Key::O) {
            self.pick_open();
        }
        if hit(Modifiers::COMMAND, Key::N) {
            return self.new_package();
        }
        // Ctrl+Shift+F vem antes, porque Ctrl+F também aceitaria.
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::F) {
            return self.open_finder();
        }
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::G) {
            return self.open_shelf();
        }
        if hit(Modifiers::COMMAND, Key::F) && !self.open_find(false) {
            self.focus_finder();
        }
        if hit(Modifiers::COMMAND, Key::H) {
            self.open_find(true);
        }
        if hit(Modifiers::COMMAND, Key::E) && self.doc.is_some() {
            self.pick_extract();
        }
        if hit(Modifiers::COMMAND, Key::S) {
            return self.save_or_apply();
        }
        if let Some(e) = self.tabs.current().map(|e| e.serial) {
            // Ctrl+Shift+Tab vem antes, porque Ctrl+Tab também aceitaria.
            let back = hit(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
            if back || hit(Modifiers::CTRL, Key::Tab) {
                return self.turn_tab(back);
            }
            if hit(Modifiers::COMMAND, Key::W) || hit(Modifiers::COMMAND, Key::F4) {
                return self.leave_text(After::Close(vec![e]));
            }
        }
        if ctx.text_edit_focused() || self.tabs.current().is_some_and(|e| e.in_grid(&ctx)) {
            return;
        }
        // Ctrl+Shift+Z vem antes, porque Ctrl+Z também aceitaria.
        if hit(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || hit(Modifiers::COMMAND, Key::Y) {
            return self.undo(true);
        }
        if hit(Modifiers::COMMAND, Key::Z) {
            return self.undo(false);
        }
        // O resto vale para a lista, que agora não aparece.
        if self.panel.is_some() {
            return;
        }
        // Com Tab num botão, Enter e Espaço são dele.
        let free = ctx.memory(|m| m.focused().is_none());
        if hit(Modifiers::COMMAND, Key::A) {
            self.selected = self.rows.iter().map(|r| r.path.clone()).collect();
        }
        if hit(Modifiers::NONE, Key::Backspace) {
            self.up();
        }
        if free && self.sound().is_some() && hit(Modifiers::NONE, Key::Space) {
            self.toggle_play();
        }
        if free && hit(Modifiers::NONE, Key::Enter) {
            let texts = self.rows.iter().filter(|r| r.kind.in_editor() && self.selected.contains(&r.path)).count();
            if self.cfg.edit_mode && texts > 1 {
                return self.edit_chosen();
            }
            if let Some(r) = self.rows.get(self.anchor).filter(|r| self.selected.contains(&r.path)).cloned() {
                self.activate(&r);
            }
        }
        if hit(Modifiers::NONE, Key::F2) {
            return self.rename_item();
        }
        if hit(Modifiers::COMMAND, Key::C) || hit(Modifiers::COMMAND, Key::Insert) {
            return self.copy(false);
        }
        if hit(Modifiers::COMMAND, Key::X) {
            return self.copy(true);
        }
        if hit(Modifiers::COMMAND, Key::V) || hit(Modifiers::SHIFT, Key::Insert) {
            return self.paste(None);
        }
        if hit(Modifiers::NONE, Key::Delete) {
            return self.delete();
        }
        let last = self.rows.len().saturating_sub(1);
        let here = self.anchor;
        let fresh = self.selected.is_empty();
        let to = if hit(Modifiers::NONE, Key::ArrowDown) {
            Some(if fresh { 0 } else { here + 1 })
        } else if hit(Modifiers::NONE, Key::ArrowUp) {
            Some(here.saturating_sub(1))
        } else if hit(Modifiers::NONE, Key::PageDown) {
            Some(here + 20)
        } else if hit(Modifiers::NONE, Key::PageUp) {
            Some(here.saturating_sub(20))
        } else if hit(Modifiers::NONE, Key::Home) {
            Some(0)
        } else if hit(Modifiers::NONE, Key::End) {
            Some(last)
        } else {
            None
        };
        if let Some(i) = to.filter(|_| !self.rows.is_empty()) {
            self.click(i.min(last), false, false);
            self.scroll_to = Some(i.min(last));
        }
    }

    /// Áudios que vieram com outros arquivos: a vez deles é quando a pessoa já leu os avisos.
    fn waiting_audio(&mut self) {
        if self.dialog.is_none() && self.job.is_none() && self.loading.is_none() && !self.audio.is_empty() {
            let audio = std::mem::take(&mut self.audio);
            self.sounds_from(audio);
        }
    }

    fn pick_open(&mut self) {
        let dir = self.folder.clone();
        self.pick(move || {
            let path = rfd::FileDialog::new()
                .set_title(tr("Abrir", "Open"))
                .set_directory(dir)
                .add_filter(tr("Pacotes e compactados", "Packages and archives"), &["ff", "iwd", "ipak", "sabs", "sabl", "zip", "rar", "7z", "tar", "gz", "tgz", "zst", "pk3"])
                .add_filter(tr("Imagens e sons do jogo", "Game images and sounds"), &["iwi", "dds", "wav", "xwma", "wma", "flac", "mp3", "ogg", "m4a", "aiff"])
                .add_filter(tr("Todos os arquivos", "All files"), &["*"])
                .pick_file()?;
            Some(Msg::Picked(Some(Pick::Open(path))))
        });
    }

    pub fn pick_extract(&mut self) {
        let dir = self.doc.as_ref().and_then(|d| d.path.parent().map(PathBuf::from)).unwrap_or_default();
        self.pick(move || {
            let path = rfd::FileDialog::new().set_title(tr("Extrair para", "Extract to")).set_directory(dir).pick_folder()?;
            Some(Msg::Picked(Some(Pick::ExtractTo(path))))
        });
    }

    fn pick_inputs(&mut self, folder: bool) {
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(tr("O que compactar", "What to compress"));
            let paths = if folder { d.pick_folders()? } else { d.pick_files()? };
            Some(Msg::Picked(Some(Pick::Inputs(paths))))
        });
    }

    fn pick_insert(&mut self, folders: bool, into: String) {
        self.pick(move || {
            let d = rfd::FileDialog::new().set_title(tr("O que inserir no pacote", "What to insert into the package"));
            let paths = if folders { d.pick_folders()? } else { d.pick_files()? };
            Some(Msg::Picked(Some(Pick::Insert(paths, into))))
        });
    }

    /// Os comandos de edição, com os atalhos. Num ponto vazio da lista, ficam de fora os que pedem um item escolhido.
    fn edit_menu(&mut self, ui: &mut egui::Ui, blank: bool) {
        ui.set_min_width(230.0);
        let mode = self.cfg.edit_mode;
        let some = mode && !self.selected.is_empty() && self.panel.is_none();
        let (editable, waiting) = (self.editable(), !pending::packages().is_empty());
        let label = |redo: bool| {
            let word = if redo { tr("Refazer", "Redo") } else { tr("Desfazer", "Undo") };
            self.history.next(redo).map_or(word.to_owned(), |s| format!("{word}: {}", s.label))
        };
        let undo = [(0, label(false), "Ctrl+Z", mode && self.history.next(false).is_some()), (1, label(true), "Ctrl+Y", mode && self.history.next(true).is_some())];
        let rest = [
            (2, tr("Recortar", "Cut").to_owned(), "Ctrl+X", some && editable),
            (3, tr("Copiar", "Copy").to_owned(), "Ctrl+C", some),
            (4, tr("Colar", "Paste").to_owned(), "Ctrl+V", self.can_paste()),
            (5, tr("Apagar", "Delete").to_owned(), "Del", some && editable),
            (8, tr("Renomear…", "Rename…").to_owned(), "F2", some && editable && self.selected.len() == 1),
            (6, tr("Aplicar alterações", "Apply changes").to_owned(), "Ctrl+S", waiting),
            (7, tr("Descartar alterações", "Discard changes").to_owned(), "", mode && waiting),
        ];
        let mut chosen = None;
        for (k, text, keys, on) in undo.into_iter().chain(rest) {
            if blank && (matches!(k, 2 | 3 | 5 | 8) || k > 5 && !waiting) {
                continue;
            }
            if !blank && k == 2 || k == 6 {
                ui.separator();
            }
            if ui.add_enabled(on, egui::Button::new(text).shortcut_text(keys)).clicked() {
                chosen = Some(k);
                ui.close();
            }
        }
        match chosen {
            Some(0) => self.undo(false),
            Some(1) => self.undo(true),
            Some(2) => self.copy(true),
            Some(3) => self.copy(false),
            Some(4) => self.paste(None),
            Some(5) => self.delete(),
            Some(6) => self.apply(),
            Some(8) => self.rename_item(),
            Some(_) => self.discard(),
            None => {}
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        // Numa janela estreita, os nomes curtos deixam todos os botões caberem.
        let narrow = ui.available_width() < 1165.0;
        ui.horizontal(|ui| {
            if ui.add(theme::primary(tr("Abrir", "Open"))).on_hover_text("Ctrl+O").clicked() {
                self.pick_open();
            }
            let tip = tr("Mostra tudo o que há numa pasta, com as pastas de dentro. As texturas de um arquivo servem para a prévia dos outros. (Ctrl+Shift+O)", "Shows everything in a folder, including its subfolders. The textures of one file are used in the preview of the others. (Ctrl+Shift+O)");
            if ui.add_enabled(self.job.is_none(), egui::Button::new(if narrow { tr("Pasta", "Folder") } else { tr("Carregar pasta", "Load folder") })).on_hover_text(tip).clicked() {
                self.pick_folder();
            }
            if !narrow {
                ui.separator();
            }
            let ready = self.doc.is_some() && self.job.is_none();
            let tip = if self.doc.is_some() { tr("Extrair o que está no pacote", "Extract what is in the package") } else { tr("Abra um pacote para extrair", "Open a package to extract") };
            ui.add_enabled_ui(ready, |ui| {
                let r = ui.menu_button(menu_label(tr("Extrair", "Extract")), |ui| self.extract_menu(ui));
                r.response.on_hover_text(tip).on_disabled_hover_text(tip);
            });
            if ui.checkbox(&mut self.cfg.convert, tr("PNG e WAV", "PNG and WAV")).on_hover_text(tr("Ao extrair, converte imagens para PNG e sons para WAV", "When extracting, converts images to PNG and sounds to WAV")).changed() {
                self.cfg.save();
            }
            let tip = tr(
                "Ao extrair, grava os scripts compilados do BO2 como código-fonte. Os de WaW e BO1 já são texto.",
                "When extracting, writes compiled BO2 scripts as source code. WaW and BO1 scripts are already text.",
            );
            if ui.checkbox(&mut self.cfg.decompile, if narrow { tr("Descompilar", "Decompile") } else { tr("Descompilar GSC/CSC", "Decompile GSC/CSC") }).on_hover_text(tip).changed() {
                self.cfg.save();
            }
            ui.separator();
            let tip = tr("Libera inserir, criar, editar, renomear, apagar, copiar, colar, recortar, desfazer e refazer", "Enables insert, create, edit, rename, delete, copy, paste, cut, undo and redo");
            if ui.checkbox(&mut self.cfg.edit_mode, if narrow { tr("Edição", "Edit") } else { tr("Modo de edição", "Edit mode") }).on_hover_text(tip).changed() {
                self.edit_mode_changed();
            }
            ui.add_enabled_ui(self.cfg.edit_mode && self.job.is_none(), |ui| {
                let r = ui.menu_button(menu_label(tr("Editar", "Edit")), |ui| self.edit_menu(ui, false));
                if !self.cfg.edit_mode {
                    r.response.on_disabled_hover_text(tr("Ligue o Modo de edição", "Turn on Edit mode"));
                }
            });
            ui.separator();
            if ui.add_enabled(ready, egui::Button::new(tr("Testar", "Test"))).on_hover_text(tr("Verifica se o pacote está íntegro", "Checks whether the package is intact")).clicked() {
                if let Some(d) = &self.doc {
                    self.run(Task::Test(d.path.clone(), d.password.clone()));
                }
            }
            ui.menu_button(menu_label(tr("Compactar", "Compress")), |ui| {
                if ui.button(tr("Arquivos…", "Files…")).clicked() {
                    self.pick_inputs(false);
                    ui.close();
                }
                if ui.button(tr("Pastas…", "Folders…")).clicked() {
                    self.pick_inputs(true);
                    ui.close();
                }
            });
            self.tools_menu(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr("Opções", "Options")).clicked() {
                    self.dialog = Some(Dialog::Settings { shell: shell::enabled() });
                }
            });
        });
    }

    /// As três formas de extrair. Com itens escolhidos, só eles saem.
    fn extract_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(230.0);
        let few = !self.selected.is_empty();
        let whole = if few { tr("Extrair seleção…", "Extract selection…") } else { tr("Extrair tudo…", "Extract all…") };
        let options = [
            (whole, "Ctrl+E", tr("Escolher a pasta de destino", "Choose the destination folder")),
            (tr("Extrair aqui", "Extract here"), "", tr("Na mesma pasta do pacote", "In the same folder as the package")),
            (tr("Extrair em pasta", "Extract to folder"), "", tr("Numa pasta com o nome do pacote", "In a folder named after the package")),
        ];
        for (i, (label, keys, tip)) in options.into_iter().enumerate() {
            let mut button = egui::Button::new(label);
            if !keys.is_empty() {
                button = button.shortcut_text(keys);
            }
            if ui.add(button).on_hover_text(tip).clicked() {
                ui.close();
                match i {
                    0 => self.pick_extract(),
                    1 => self.extract(ExtractTarget::Here, true),
                    _ => self.extract(ExtractTarget::ToFolder, true),
                }
            }
        }
    }

    /// O botão + da lista, que vale para a pasta aberta.
    fn plus_button(&mut self, ui: &mut egui::Ui) {
        let (mode, editable) = (self.cfg.edit_mode, self.editable());
        let tip = if !mode {
            tr("Ligue o Modo de edição", "Turn on Edit mode")
        } else if !editable {
            tr("Este formato só pode ser lido", "This format can only be read")
        } else {
            tr("Inserir ou criar arquivos na pasta aberta", "Insert or create files in the open folder")
        };
        ui.add_enabled_ui(mode && editable && self.job.is_none() && self.loading.is_none(), |ui| {
            let r = ui.menu_button(RichText::new("+").strong(), |ui| self.plus_menu(ui, &self.here()));
            r.response.on_hover_text(tip).on_disabled_hover_text(tip);
        });
    }

    /// Inserir o que já existe no disco, ou criar um arquivo de texto, na pasta `into`.
    fn plus_menu(&mut self, ui: &mut egui::Ui, into: &str) {
        ui.set_min_width(150.0);
        let open = self.doc.is_some();
        let tip = tr("Abra um pacote para inserir arquivos nele", "Open a package to insert files into it");
        ui.add_enabled_ui(open && self.cfg.edit_mode && self.editable(), |ui| {
            let r = ui.menu_button(tr("Inserir", "Insert"), |ui| {
                for (folders, label) in [(false, tr("Arquivos…", "Files…")), (true, tr("Pastas…", "Folders…"))] {
                    if ui.button(label).clicked() {
                        self.pick_insert(folders, into.to_owned());
                        ui.close();
                    }
                }
            });
            r.response.on_disabled_hover_text(if open { self.cannot_insert() } else { tip });
        });
        if let Some(ext) = create_menu(ui, self.cannot_create()) {
            self.new_file(ext.to_owned(), into.to_owned());
        }
    }

    /// O menu do botão direito num ponto vazio da lista: vale para a pasta aberta.
    fn blank_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(230.0);
        self.plus_menu(ui, &self.here());
        ui.separator();
        self.edit_menu(ui, true);
        ui.separator();
        if ui.add_enabled(!self.rows.is_empty(), egui::Button::new(tr("Selecionar tudo", "Select all")).shortcut_text("Ctrl+A")).clicked() {
            self.selected = self.rows.iter().map(|r| r.path.clone()).collect();
            ui.close();
        }
        if self.doc.is_some() {
            ui.separator();
            self.extract_menu(ui);
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        if self.in_loaded() || matches!(&self.panel, Some(Panel::Shelf(s)) if s.folder) {
            // As categorias são as da pasta inteira, e não as do pacote.
            self.loaded_kinds(ui);
        } else if let Some(d) = &self.doc {
            ui.label(muted(tr("CONTEÚDO", "CONTENTS")).small());
            let total: usize = d.counts.values().sum();
            let all = (None, tr("Todos", "All"), total);
            let rest = Kind::FILTERS.iter().map(|&k| {
                let extra = if k == Kind::Other { d.counts.get(&(Kind::Package as u8)).copied().unwrap_or(0) } else { 0 };
                (Some(k), k.label(), d.counts.get(&(k as u8)).copied().unwrap_or(0) + extra)
            });
            for (kind, label, n) in std::iter::once(all).chain(rest) {
                if n == 0 && kind.is_some() && kind != self.filter {
                    continue;
                }
                let on = self.filter == kind;
                if category(ui, on, kind, label, n) {
                    chosen = Some(kind);
                }
            }
            if d.listing.format == ArchiveFormat::FastFile {
                ui.add_space(6.0);
                let before = self.cfg.hide_references;
                ui.checkbox(&mut self.cfg.hide_references, tr("Ocultar referências", "Hide references")).on_hover_text(tr("Itens que este pacote cita, mas que ficam em outro pacote do jogo", "Items this package mentions that are stored in another game package"));
                if before != self.cfg.hide_references {
                    self.recount();
                    self.refresh();
                }
            }
            ui.add_space(14.0);
        }
        if let Some(k) = chosen {
            self.filter = k;
            self.refresh();
        }
        if !self.cfg.recent.is_empty() {
            ui.label(muted(tr("RECENTES", "RECENT")).small());
            let mut open = None;
            for p in &self.cfg.recent {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if ui.add(egui::Button::new(name.as_ref()).frame(false).truncate()).on_hover_text(p.display().to_string()).clicked() {
                    open = Some(p.clone());
                }
            }
            if let Some(p) = open {
                if p.is_dir() {
                    self.load_folder(vec![p]);
                } else if p.exists() {
                    self.open(p);
                } else {
                    self.cfg.recent.retain(|x| *x != p);
                    self.status = tr("Esse arquivo não existe mais.", "That file no longer exists.").into();
                }
            }
        }
    }

    /// Os tipos do que há na pasta carregada. "Todos" é a própria pasta, como está no disco.
    fn loaded_kinds(&mut self, ui: &mut egui::Ui) {
        let Some(l) = &self.loaded else { return };
        ui.label(muted(tr("NA PASTA INTEIRA", "IN THE WHOLE FOLDER")).small());
        let shelf = match &self.panel {
            Some(Panel::Shelf(s)) if s.folder => Some(s.kind),
            _ => None,
        };
        let mut chosen = None;
        let others = l.counts.get(&(Kind::Package as u8)).copied().unwrap_or(0);
        if category(ui, shelf.is_none(), None, tr("Todos", "All"), crate::tree::total(l)) {
            chosen = Some(None);
        }
        for k in Kind::FILTERS {
            let n = l.counts.get(&(k as u8)).copied().unwrap_or(0) + if k == Kind::Other { others } else { 0 };
            if n > 0 && category(ui, shelf == Some(Some(k)), Some(k), k.label(), n) {
                chosen = Some(Some(k));
            }
        }
        ui.add_space(14.0);
        match (chosen, &mut self.panel) {
            (Some(None), Some(_)) => self.close_panel(),
            // O que já foi escrito continua valendo para o outro tipo.
            (Some(kind), Some(Panel::Shelf(s))) if s.folder => {
                s.kind = kind;
                s.find();
            }
            (Some(kind @ Some(_)), _) => self.search_loaded(kind),
            _ => {}
        }
    }

    /// Endereço em trechos clicáveis. Devolve o trecho escolhido e o seguinte, que é de onde a pessoa veio.
    fn address(&self, ui: &mut egui::Ui) -> Option<(Place, Option<Place>)> {
        const PAD: f32 = 5.0;
        const GAP: f32 = 12.0;
        let mut trail = self.trail();
        let full = match &self.doc {
            Some(d) if !d.dir.is_empty() => format!("{} › {}", d.path.display(), d.dir.replace('/', " › ")),
            Some(d) => d.path.display().to_string(),
            None => self.folder.display().to_string(),
        };
        let font = egui::TextStyle::Button.resolve(ui.style());
        let wide = |ui: &egui::Ui, text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x + PAD * 2.0;
        // Mostra o fim do endereço; o começo que não couber vai para o botão "…".
        let mut room = ui.available_width();
        let mut first = trail.len();
        while first > 0 {
            let need = wide(ui, &trail[first - 1].0) + GAP;
            let reserve = if first > 1 { wide(ui, "…") + GAP } else { 0.0 };
            if need + reserve > room && first < trail.len() {
                break;
            }
            room -= need;
            first -= 1;
        }
        let mut chosen = None;
        ui.spacing_mut().button_padding = vec2(PAD, 3.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        let arrow = |ui: &mut egui::Ui| ui.add_sized([GAP, 20.0], egui::Label::new(muted("›")));
        if first > 0 {
            ui.menu_button("…", |ui| {
                for (i, (name, _)) in trail[..first].iter().enumerate() {
                    if ui.button(name).clicked() {
                        chosen = Some(i);
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(&full);
            arrow(ui);
        }
        for (i, (name, _)) in trail.iter().enumerate().skip(first) {
            let last = i + 1 == trail.len();
            let text = if last { RichText::new(name).color(theme::now().text) } else { muted(name) };
            if ui.add(egui::Button::new(text).frame_when_inactive(false).truncate()).on_hover_text(&full).clicked() {
                chosen = Some(i);
            }
            if !last {
                arrow(ui);
            }
        }
        chosen.map(|i| {
            let mut rest = trail.drain(i..).map(|x| x.1);
            let place = rest.next();
            (place, rest.next())
        })
        .and_then(|(p, next)| Some((p?, next)))
    }

    fn list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            self.plus_button(ui);
            if ui.button("⬆").on_hover_text(tr("Um nível acima (Backspace)", "One level up (Backspace)")).clicked() {
                self.up();
            }
            for (redo, icon, word, keys) in [(false, "⮪", tr("Desfazer", "Undo"), "Ctrl+Z"), (true, "⮫", tr("Refazer", "Redo"), "Ctrl+Y")] {
                let step = self.history.next(redo);
                let tip = step.map_or(format!("{word} ({keys})"), |s| format!("{word}: {} ({keys})", s.label));
                let r = ui.add_enabled(self.cfg.edit_mode && step.is_some() && self.job.is_none(), egui::Button::new(icon)).on_hover_text(&tip).on_disabled_hover_text(&tip);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
                if r.clicked() {
                    self.undo(redo);
                }
            }
            let width = 170.0_f32.min(ui.available_width() * 0.4);
            let size = vec2(ui.available_width() - width - 12.0, 26.0);
            let went = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                let went = self.address(ui);
                ui.allocate_space(vec2(ui.available_width(), 0.0));
                went
            });
            if let Some((place, from)) = went.inner {
                match (place, from) {
                    (Place::Disk(p), Some(Place::Disk(child))) => self.browse_to(p, &child),
                    (Place::Disk(p), _) => match self.doc.as_ref().map(|d| d.path.clone()) {
                        Some(file) => self.browse_to(p, &file),
                        None => self.browse(p),
                    },
                    (Place::Package(p), Some(Place::Package(child))) => self.go(p, Some(&child)),
                    (Place::Package(p), _) => self.go(p, None),
                }
            }
            let r = ui.add_sized([width, 26.0], egui::TextEdit::singleline(&mut self.search).hint_text(tr("Buscar (Ctrl+F)", "Search (Ctrl+F)")).align(egui::Align2::LEFT_CENTER));
            if std::mem::take(&mut self.focus_search) {
                r.request_focus();
            }
            if r.changed() {
                self.refresh();
            }
        });
        ui.add_space(4.0);
        if self.loading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(muted(tr("Abrindo…", "Opening…")));
            });
        }
        // Vem antes das linhas: elas ficam por cima, e o que sobra é o ponto vazio.
        let area = ui.available_rect_before_wrap();
        let blank = ui.interact(area, ui.scope_id().with("vazio"), Sense::click());
        blank.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Área vazia da lista", "Empty area of the list")));
        if (blank.clicked() || blank.secondary_clicked()) && !self.selected.is_empty() {
            self.selected.clear();
        }
        if self.loading.is_none() {
            blank.context_menu(|ui| self.blank_menu(ui));
        }
        if self.rows.is_empty() && self.loading.is_none() {
            let text = if self.search.is_empty() { tr("Nada para mostrar aqui.", "Nothing to show here.") } else { tr("Nenhum item com esse nome.", "No item with that name.") };
            ui.centered_and_justified(|ui| ui.add(egui::Label::new(muted(text)).selectable(false)));
            let grid = Grid { body: area, row: 0, top: area.top(), pitch: 1.0, offset: 0.0, most: 0.0 };
            self.select_band(ui, &grid, blank.is_pointer_button_down_on());
            return;
        }
        let rows = std::mem::take(&mut self.rows);
        let alt = ui.input(|i| i.modifiers.alt) || drag::right_alt();
        let (mut pressed, mut first, mut last) = (blank.is_pointer_button_down_on(), None, None);
        let (mut clicked, mut double, mut dragged, mut sort_by, mut menu, mut create) = (None, None, None, None, None, None);
        let in_doc = self.doc.is_some();
        let editable = self.editable();
        let insertable = in_doc && editable;
        let no_create = self.cannot_create();
        let dims = self.clip.as_ref().filter(|c| c.dims(self.doc.as_ref().map(|d| d.path.as_path()))).map(|c| c.paths.clone()).unwrap_or_default();
        let packed = in_doc && rows.iter().any(|r| r.packed.is_some());
        let sized = rows.iter().any(|r| r.size.is_some());
        let dated = rows.iter().any(|r| !r.modified.is_empty());
        ui.style_mut().interaction.selectable_labels = false;
        let mut table = TableBuilder::new(ui)
            .id_salt((in_doc, sized, packed, dated))
            .striped(true)
            .sense(Sense::click_and_drag())
            .auto_shrink(false)
            .animate_scrolling(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::remainder().at_least(160.0).clip(true));
        if sized {
            table = table.column(Column::initial(84.0).at_least(60.0).resizable(true));
        }
        if packed {
            table = table.column(Column::initial(90.0).at_least(60.0).resizable(true));
        }
        table = table.column(Column::initial(110.0).at_least(60.0).clip(true).resizable(true));
        if dated {
            table = table.column(Column::initial(125.0).at_least(60.0).clip(true).resizable(true));
        }
        if let Some(i) = self.scroll_to.take() {
            table = table.scroll_to_row(i, None);
        }
        if let Some(to) = self.band.as_ref().and_then(|b| b.scroll) {
            table = table.vertical_scroll_offset(to);
        }
        let current = self.sort;
        let mut titles = vec![(Sort::Name, tr("Nome", "Name"))];
        if sized {
            titles.push((Sort::Size, tr("Tamanho", "Size")));
        }
        if packed {
            titles.push((Sort::Packed, tr("Compactado", "Packed")));
        }
        titles.push((Sort::Note, tr("Tipo", "Type")));
        if dated {
            titles.push((Sort::Modified, tr("Modificado", "Modified")));
        }
        let shown = table
            .header(24.0, |mut h| {
                for (key, title) in titles {
                    h.col(|ui| {
                        let mark = if current.0 != key { "" } else if current.1 { " ▲" } else { " ▼" };
                        let text = muted(format!("{title}{mark}"));
                        if ui.add(egui::Label::new(text).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            sort_by = Some(key);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, rows.len(), |mut line| {
                    let i = line.index();
                    let r = &rows[i];
                    line.set_selected(self.selected.contains(&r.path));
                    let faint = r.empty || dims.contains(&r.path);
                    let text = |s: &str| if faint { muted(s) } else { RichText::new(s) };
                    line.col(|ui| {
                        ui.add_sized([20.0, 20.0], egui::Label::new(RichText::new(r.kind.icon()).color(if faint { theme::now().muted } else { icon_color(r.kind) })));
                        ui.add(egui::Label::new(text(&r.name)).truncate());
                    });
                    let size = |n: Option<u64>| muted(n.map_or(String::new(), human));
                    if sized {
                        line.col(|ui| {
                            ui.label(size(r.size));
                        });
                    }
                    if packed {
                        line.col(|ui| {
                            ui.label(size(r.packed));
                        });
                    }
                    line.col(|ui| {
                        ui.add(egui::Label::new(muted(&r.note)).truncate());
                    });
                    if dated {
                        line.col(|ui| {
                            ui.add(egui::Label::new(muted(&r.modified)).truncate());
                        });
                    }
                    let resp = line.response();
                    let place = (i, resp.rect.top(), resp.rect.height());
                    first.get_or_insert(place);
                    last = Some(place);
                    pressed |= alt && resp.is_pointer_button_down_on();
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &r.name));
                    if resp.double_clicked() {
                        double = Some(i);
                    } else if resp.clicked() {
                        clicked = Some(i);
                    }
                    if resp.secondary_clicked() && !self.selected.contains(&r.path) {
                        clicked = Some(i);
                    }
                    if resp.drag_started_by(egui::PointerButton::Primary) {
                        dragged = Some(i);
                    }
                    resp.context_menu(|ui| {
                        for (k, label) in [
                            (0, tr("Abrir", "Open")),
                            (11, tr("Abrir no editor", "Open in editor")),
                            (1, tr("Extrair para…", "Extract to…")),
                            (2, tr("Extrair aqui", "Extract here")),
                            (7, tr("Recortar", "Cut")),
                            (8, tr("Copiar", "Copy")),
                            (9, tr("Colar", "Paste")),
                            (10, tr("Apagar", "Delete")),
                            (12, tr("Renomear…", "Rename…")),
                            (6, tr("Inserir arquivos…", "Insert files…")),
                            (3, tr("Compactar…", "Compress…")),
                            (4, tr("Copiar nome", "Copy name")),
                            (5, tr("Ir para o local do arquivo", "Go to file location")),
                        ] {
                            let fits = match k {
                                0 => r.kind == Kind::Folder || (!in_doc && r.kind == Kind::Package),
                                1 | 2 => in_doc,
                                3 => !in_doc,
                                6 => insertable,
                                7 | 9 | 10 | 12 => editable,
                                11 => r.kind.in_editor(),
                                _ => true,
                            };
                            if matches!(k, 7 | 6 | 3) && fits {
                                ui.separator();
                            }
                            let keys = match k {
                                7 => "Ctrl+X",
                                8 => "Ctrl+C",
                                9 => "Ctrl+V",
                                10 => "Del",
                                12 => "F2",
                                _ => "",
                            };
                            let mut button = egui::Button::new(label);
                            if !keys.is_empty() {
                                button = button.shortcut_text(keys);
                            }
                            let on = match k {
                                9 => self.can_paste(),
                                12 => self.cfg.edit_mode && self.selected.len() < 2,
                                6..=8 | 10 | 11 => self.cfg.edit_mode,
                                _ => true,
                            };
                            if fits && ui.add_enabled(on, button).clicked() {
                                menu = Some((k, i));
                                ui.close();
                            }
                            // Logo depois de Inserir, ou de Apagar onde não há o que inserir.
                            if k == 6 {
                                if let Some(ext) = create_menu(ui, no_create) {
                                    create = Some((ext, r.path.clone(), r.kind == Kind::Folder));
                                }
                            }
                        }
                    });
                });
            });
        let target = double.or(menu.map(|m| m.1)).and_then(|i| rows.get(i).cloned());
        self.rows = rows;
        if let (Some((row, top, height)), Some((end, bottom, _))) = (first, last) {
            let pitch = if end > row { (bottom - top) / (end - row) as f32 } else { height };
            let grid = Grid { body: shown.inner_rect, row, top, pitch, offset: shown.state.clamped_offset().y, most: (shown.content_size.y - shown.inner_rect.height()).max(0.0) };
            if self.select_band(ui, &grid, pressed) {
                // O que o mouse está arrastando não são os itens.
                dragged = None;
            }
        }
        if let Some(path) = dragged.map(|i| self.rows[i].path.clone()) {
            // Arrastar um item fora da seleção leva só ele.
            if !self.selected.contains(&path) {
                self.selected = [path].into();
                self.anchor = dragged.unwrap_or_default();
            }
            self.dragged = true;
            self.ctx.request_repaint();
        }
        let m = self.ctx.input(|i| i.modifiers);
        if let Some(i) = clicked {
            self.click(i, m.command, m.shift);
        }
        if let (Some(i), Some(r)) = (double, &target) {
            // Com a janela ocupada, os dois cliques podem chegar juntos.
            if !self.selected.contains(&r.path) {
                self.click(i, false, false);
            }
            self.activate(r);
        }
        if let (Some((k, _)), Some(r)) = (menu, &target) {
            self.row_menu(k, r);
        }
        if let Some((ext, path, folder)) = create {
            // Numa pasta, o arquivo fica dentro dela. Num arquivo, ao lado dele.
            let into = if folder { path } else { path.rsplit_once(['/', '\\']).map_or(String::new(), |x| x.0.to_owned()) };
            self.new_file(ext.to_owned(), into);
        }
        if let Some(key) = sort_by {
            self.sort = (key, if self.sort.0 == key { !self.sort.1 } else { true });
            self.refresh();
        }
    }

    fn row_menu(&mut self, action: u8, row: &Row) {
        match action {
            0 => self.activate(row),
            1 => self.pick_extract(),
            2 => self.extract(ExtractTarget::Here, true),
            3 => {
                let inputs = self.rows.iter().filter(|r| self.selected.contains(&r.path)).map(|r| PathBuf::from(&r.path)).collect();
                self.new_archive(inputs);
            }
            4 => self.ctx.copy_text(row.name.clone()),
            // Numa pasta, os arquivos entram nela. Num arquivo, na pasta dele.
            6 if row.kind == Kind::Folder => self.pick_insert(false, row.path.clone()),
            6 => self.pick_insert(false, row.path.rsplit_once('/').map_or(String::new(), |x| x.0.to_owned())),
            7 => self.copy(true),
            8 => self.copy(false),
            9 => self.paste((row.kind == Kind::Folder).then(|| row.path.clone())),
            10 => self.delete(),
            11 => self.edit_chosen(),
            12 => self.rename_item(),
            _ => self.reveal(row),
        }
    }

    fn preview_pane(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &mut self.view else {
            ui.centered_and_justified(|ui| ui.label(muted(tr("Selecione um item para ver a imagem, ouvir o som ou ler o texto.", "Select an item to see the image, hear the sound or read the text."))));
            return;
        };
        ui.add(egui::Label::new(RichText::new(&v.name).strong().size(16.0)).truncate()).on_hover_text(&v.name);
        let Some(reply) = &v.reply else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(muted(tr("Carregando a prévia…", "Loading the preview…")));
            });
            return;
        };
        let size = human(reply.size);
        let (mut save, mut shape) = (None, false);
        let mut buttons = |ui: &mut egui::Ui, convert: Option<&str>| {
            ui.horizontal(|ui| {
                if let Some(c) = convert {
                    if ui.add(theme::primary(c)).clicked() {
                        save = Some(true);
                    }
                }
                if ui.button(tr("Salvar original", "Save original")).clicked() {
                    save = Some(false);
                }
            });
        };
        match &reply.content {
            Content::Error(e) => {
                ui.add_space(10.0);
                ui.label(RichText::new(e).color(theme::now().muted));
                let locked = e.contains(tr("senha", "password"));
                if reply.size > 0 {
                    buttons(ui, None);
                }
                if locked && ui.button(tr("Digitar senha", "Enter password")).clicked() {
                    self.dialog = Some(Dialog::Password { wait: Waiting::Preview, text: String::new(), wrong: false });
                }
            }
            Content::Image(img) => {
                ui.label(muted(format!("{} × {} · {} · {size}", img.width, img.height, img.label)));
                buttons(ui, Some(tr("Salvar PNG", "Save PNG")));
                ui.horizontal(|ui| {
                    for (c, l, tip) in [
                        (Channels::Rgba, "Normal", tr("Cores com transparência", "Colors with transparency")),
                        (Channels::Rgb, tr("Só cores", "Colors only"), tr("Ignora a transparência", "Ignores transparency")),
                        (Channels::Alpha, tr("Alfa", "Alpha"), tr("Mostra só o canal alfa", "Shows only the alpha channel")),
                    ] {
                        if ui.selectable_label(v.channels == c, l).on_hover_text(tip).clicked() {
                            v.channels = c;
                            v.texture = None;
                        }
                    }
                    ui.separator();
                    if ui.selectable_label(v.zoom == 0.0, tr("Ajustar", "Fit")).clicked() {
                        (v.zoom, v.pan) = (0.0, vec2(0.0, 0.0));
                    }
                    if ui.selectable_label(v.zoom == 1.0, "100%").clicked() {
                        (v.zoom, v.pan) = (1.0, vec2(0.0, 0.0));
                    }
                });
                let mode = v.channels;
                let tex = v.texture.get_or_insert_with(|| {
                    // Placas antigas têm limite de textura; reduz pulando pixels.
                    let max = ui.input(|i| i.max_texture_side).max(1);
                    let step = img.width.max(img.height).div_ceil(max).max(1);
                    let (w, h) = (img.width.div_ceil(step), img.height.div_ceil(step));
                    let mut px = Vec::with_capacity(w * h);
                    for y in (0..img.height).step_by(step) {
                        for x in (0..img.width).step_by(step) {
                            let o = (y * img.width + x) * 4;
                            let p = &img.rgba[o..o + 4];
                            px.push(match mode {
                                Channels::Rgba => Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]),
                                Channels::Rgb => Color32::from_rgb(p[0], p[1], p[2]),
                                Channels::Alpha => Color32::from_gray(p[3]),
                            });
                        }
                    }
                    let options = egui::TextureOptions { magnification: egui::TextureFilter::Nearest, ..egui::TextureOptions::LINEAR };
                    ui.ctx().load_texture("previa", egui::ColorImage::new([w, h], px), options)
                });
                let id = tex.id();
                let (area, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                let full = vec2(img.width as f32, img.height as f32);
                // 100% quer dizer um pixel da imagem por pixel da tela.
                let unit = 1.0 / ui.ctx().pixels_per_point();
                let fit = ((area.width() / full.x).min(area.height() / full.y) / unit).min(8.0);
                let mut zoom = if v.zoom > 0.0 { v.zoom } else { fit };
                if let Some(at) = r.hover_pos() {
                    let wheel = ui.input(|i| i.smooth_scroll_delta.y);
                    if wheel != 0.0 {
                        let new = (zoom * (wheel / 200.0).exp()).clamp(0.05, 32.0);
                        let from = at - area.center() - v.pan;
                        v.pan += from * (1.0 - new / zoom);
                        zoom = new;
                        v.zoom = new;
                    }
                }
                if r.dragged() {
                    v.pan += r.drag_delta();
                }
                if r.double_clicked() {
                    (v.zoom, v.pan) = (0.0, vec2(0.0, 0.0));
                }
                let p = ui.painter_at(area);
                p.rect_filled(area, 6.0, theme::now().bg);
                let rect = egui::Rect::from_center_size(area.center() + v.pan, full * zoom * unit);
                checkers(&p, rect.intersect(area));
                p.image(id, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                p.text(area.right_bottom() - vec2(8.0, 6.0), egui::Align2::RIGHT_BOTTOM, format!("{:.0}%", zoom * 100.0), egui::FontId::proportional(12.0), theme::now().muted);
            }
            Content::Audio(s) => {
                let pcm = s.pcm.clone();
                let peaks = s.peaks.clone();
                let ch = match pcm.channels {
                    1 => "mono".to_owned(),
                    2 => tr("estéreo", "stereo").to_owned(),
                    n => t!("{n} canais", "{n} channels"),
                };
                ui.label(muted(format!("{} · {} Hz · {ch} · {size}", pcm.codec, pcm.rate)));
                buttons(ui, Some(tr("Salvar WAV", "Save WAV")));
                ui.add_space(8.0);
                self.audio(ui, &pcm, &peaks);
            }
            Content::Text { text, truncated } => {
                shape = v.data && ui.button(tr("Ver em 3D", "See in 3D")).clicked();
                ui.label(muted(format!("{size}{}", if *truncated { tr(" · mostrando só o começo", " · showing only the beginning") } else { "" })));
                let mut copy = false;
                buttons(ui, None);
                if ui.button(tr("Copiar texto", "Copy text")).clicked() {
                    copy = true;
                }
                egui::ScrollArea::both().auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut text.as_str()).code_editor().desired_width(f32::INFINITY));
                });
                if copy {
                    self.ctx.copy_text(text.clone());
                }
            }
            Content::Script(script) => {
                let compiled = &mut self.cfg.show_compiled;
                ui.label(muted(t!("Script compilado do BO2 · {size}", "Compiled BO2 script · {size}")));
                ui.horizontal(|ui| {
                    ui.selectable_value(compiled, false, tr("Descompilado", "Decompiled"));
                    ui.selectable_value(compiled, true, tr("Compilado (original)", "Compiled (original)"));
                });
                buttons(ui, script.source.is_ok().then_some(tr("Salvar descompilado", "Save decompiled")));
                let text = if *compiled { Ok(&script.dump) } else { script.source.as_ref() };
                match text {
                    Ok(text) => {
                        ui.horizontal(|ui| {
                            if ui.button(tr("Copiar texto", "Copy text")).clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                            if *compiled && script.dump_cut {
                                ui.label(muted(tr("Mostrando só o começo", "Showing only the beginning")));
                            }
                        });
                        egui::ScrollArea::both().id_salt((&v.name, *compiled)).auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(text).monospace().size(12.0)).extend().selectable(true));
                        });
                    }
                    Err(e) => {
                        ui.add_space(10.0);
                        ui.label(muted(e));
                    }
                }
            }
            Content::Model(scene) => {
                let (scene, inside) = (scene.clone(), v.request.1.as_deref().is_some_and(|e| !e.ends_with(".glb")));
                let ask = solid::pane(ui, &mut v.look, &mut v.texture, &mut v.drawn, &v.request.0, inside, inside && v.request.1.as_deref().is_some_and(|e| e.starts_with("material/")), &scene);
                self.view_mode = v.look.mode;
                if let Some(a) = ask {
                    self.model_asked(a);
                }
                return;
            }
            Content::Anim(show) => {
                let show = show.clone();
                let ask = crate::motion::pane(ui, v, &show);
                self.view_mode = v.look.mode;
                if let Some(a) = ask {
                    self.motion_asked(a, &show);
                }
                return;
            }
            Content::Hex(dump) => {
                ui.label(muted(t!("Dados binários · {size}", "Binary data · {size}")));
                buttons(ui, None);
                egui::ScrollArea::both().auto_shrink(false).min_scrolled_height(0.0).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(dump).monospace().size(12.0)).extend().selectable(true));
                });
            }
        }
        if let Some(convert) = save {
            self.save_media(convert);
        }
        if shape {
            self.model_data(false);
        }
    }

    fn audio(&mut self, ui: &mut egui::Ui, pcm: &rustyrar_core::cod::audio::Pcm, peaks: &[f32]) {
        let gain = self.view.as_ref().map_or(1.0, |v| v.gain);
        let total = Self::duration(pcm);
        let now = self.position().min(total);
        let (area, r) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::click_and_drag());
        let p = ui.painter_at(area);
        p.rect_filled(area, 8.0, theme::now().bg);
        let done = if total.is_zero() { 0.0 } else { now.as_secs_f32() / total.as_secs_f32() };
        let bars = ((area.width() / 3.0) as usize).max(1);
        for b in 0..bars {
            let (a, z) = (b * peaks.len() / bars, ((b + 1) * peaks.len()).div_ceil(bars));
            let peak = peaks.get(a..z.min(peaks.len())).unwrap_or_default().iter().copied().fold(0.0, f32::max);
            let peak = (peak * gain).min(1.0);
            let x = area.left() + (b as f32 + 0.5) * area.width() / bars as f32;
            let half = (peak * (area.height() / 2.0 - 8.0)).max(1.0);
            let color = if (b as f32) < done * bars as f32 { theme::now().accent } else { theme::now().select };
            p.vline(x, area.center().y - half..=area.center().y + half, Stroke::new(2.0, color));
        }
        let x = area.left() + done * area.width();
        p.vline(x, area.y_range(), Stroke::new(1.0, theme::now().text));
        if let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged()) {
            self.seek(total.mul_f32(((at.x - area.left()) / area.width()).clamp(0.0, 1.0)));
        }
        ui.horizontal(|ui| {
            let label = if self.player.playing() { tr("⏸ Pausar", "⏸ Pause") } else { tr("▶ Tocar", "▶ Play") };
            if ui.add(theme::primary(label)).on_hover_text(tr("Espaço", "Space")).clicked() {
                self.toggle_play();
            }
            if ui.button(tr("⏹ Parar", "⏹ Stop")).clicked() {
                self.player.stop();
                self.seek(Duration::ZERO);
            }
            ui.label(format!("{} / {}", clock(now), clock(total)));
        });
        ui.horizontal(|ui| {
            ui.label(muted(tr("Volume aqui", "Volume here"))).on_hover_text(tr("Só muda o que você ouve no CODRAR.", "Only changes what you hear in CODRAR."));
            if ui.add(egui::Slider::new(&mut self.cfg.volume, 0.0..=1.0).show_value(false)).changed() {
                self.player.set_volume(self.cfg.volume);
            }
            ui.checkbox(&mut self.cfg.repeat, tr("Repetir", "Repeat"));
            ui.checkbox(&mut self.cfg.autoplay, tr("Tocar ao selecionar", "Play on select"));
        });
        self.game_volume(ui);
        if let Some(e) = &self.player.error {
            ui.label(RichText::new(e).color(theme::now().danger));
        }
    }

    /// O volume que o som terá no jogo. A prévia já toca com ele.
    fn game_volume(&mut self, ui: &mut egui::Ui) {
        let Some(mut gain) = self.view.as_ref().map(|v| v.gain) else { return };
        let before = gain;
        ui.add_space(10.0);
        ui.separator();
        ui.label(RichText::new(tr("Volume no jogo", "Volume in the game")).strong());
        ui.label(muted(tr("100% é como o som está agora. Mude e aperte Tocar para ouvir como vai ficar.", "100% is how the sound is now. Change it and press Play to hear how it will be.")));
        let mut settled = false;
        ui.horizontal(|ui| {
            if let Some(v) = volume_steps(ui, gain) {
                (gain, settled) = (v, true);
            }
            let mut shown = (gain * 100.0).round();
            let r = ui.add(egui::Slider::new(&mut shown, 0.0..=400.0).step_by(5.0).suffix("%"));
            if r.changed() {
                gain = shown / 100.0;
            }
            settled |= r.drag_stopped() || r.changed() && !r.dragged();
        });
        if let Some(v) = &mut self.view {
            v.gain = gain;
        }
        if settled && self.player.playing() {
            self.play_from(self.position());
        }
        let why = if before == 1.0 { Some(tr("Mude o volume primeiro", "Change the volume first")) } else { self.cannot_volume() };
        ui.horizontal(|ui| {
            let r = ui.add_enabled(why.is_none() && self.job.is_none(), theme::primary(tr("Guardar volume", "Save volume")));
            if r.on_disabled_hover_text(why.unwrap_or_default()).clicked() {
                self.keep_volume();
            }
            if ui.add_enabled(before != 1.0, egui::Button::new(tr("Voltar a 100%", "Back to 100%"))).clicked() {
                if let Some(v) = &mut self.view {
                    v.gain = 1.0;
                }
            }
        });
        if let Some(why) = why.filter(|_| before != 1.0) {
            ui.label(muted(format!("{why}.")));
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let text = if !self.status.is_empty() {
                self.status.clone()
            } else if let Some(d) = &self.doc {
                t!("{} · {} · {} itens", "{} · {} · {} items", d.listing.format_label, human(d.listing.archive_size), d.counts.values().sum::<usize>())
            } else {
                t!("{} itens", "{} items", self.rows.len())
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.selected.is_empty() {
                    let bytes: u64 = self.rows.iter().filter(|r| self.selected.contains(&r.path)).filter_map(|r| r.size).sum();
                    let n = self.selected.len();
                    let s = if n == 1 { tr("1 selecionado", "1 selected").to_owned() } else { t!("{n} selecionados", "{n} selected") };
                    ui.label(muted(if bytes > 0 { format!("{s} · {}", human(bytes)) } else { s }));
                }
                if let Some(f) = self.result_folder.clone() {
                    if ui.link(tr("Abrir pasta", "Open folder")).clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg(f).spawn();
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(muted(&text)).truncate()).on_hover_text(&text);
                });
            });
        });
    }

    fn job_window(&mut self) {
        let Some(j) = &self.job else { return };
        let ctx = self.ctx.clone();
        egui::Modal::new(egui::Id::unique("trabalho")).show(&ctx, |ui| {
            ui.set_width(420.0);
            ui.heading(&j.title);
            let e = j.progress.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let percent = e.as_ref().map_or(0.0, |e| e.percent);
            // Só o fim de verdade mostra 100%.
            let text = egui::RichText::new(format!("{}%", percent.floor())).strong();
            ui.add(egui::ProgressBar::new((percent / 100.0) as f32).desired_height(22.0).fill(theme::now().button).text(text));
            ui.add(egui::Label::new(muted(e.as_ref().map_or(tr("Lendo o pacote", "Reading the package"), |e| &e.current_file))).truncate());
            if let Some(e) = e.filter(|e| e.files_total > 0) {
                let size = if e.bytes_done > 0 { format!(" · {}", human(e.bytes_done)) } else { String::new() };
                ui.label(muted(t!("{} de {} arquivos{size}", "{} of {} files{size}", e.files_done, e.files_total)));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let paused = j.cancel.is_paused();
                if ui.button(if paused { tr("Continuar", "Continue") } else { tr("Pausar", "Pause") }).clicked() {
                    j.cancel.set_paused(!paused);
                }
                if ui.add_enabled(!j.cancel.is_cancelled(), egui::Button::new(tr("Cancelar", "Cancel"))).clicked() {
                    j.cancel.cancel();
                }
            });
        });
    }

    /// Desliga um aviso, se foi isso que a pessoa pediu.
    fn forget(&mut self, answer: Answer, warning: impl FnOnce(&mut Config) -> &mut bool) {
        if answer == Answer::Forget {
            *warning(&mut self.cfg) = false;
            self.cfg.save();
        }
    }

    /// Aparece enquanto houver mudanças que ainda não foram gravadas.
    fn apply_bar(&mut self, ui: &mut egui::Ui, packages: &[PathBuf]) {
        ui.horizontal(|ui| {
            let ready = self.job.is_none() && self.loading.is_none();
            let tip = tr("Grava as alterações no arquivo original (Ctrl+S)", "Writes the changes to the original file (Ctrl+S)");
            if ui.add_enabled(ready, theme::primary(tr("Aplicar alterações", "Apply changes"))).on_hover_text(tip).clicked() {
                self.apply();
            }
            let tip = if self.cfg.edit_mode { tr("Volta ao que está no arquivo original", "Goes back to what is in the original file") } else { tr("Ligue o Modo de edição", "Turn on Edit mode") };
            if ui.add_enabled(ready && self.cfg.edit_mode, egui::Button::new(tr("Descartar", "Discard"))).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                self.discard();
            }
            let all: Vec<String> = packages.iter().map(|p| p.display().to_string()).collect();
            let text = t!("Alterações ainda não gravadas em {}", "Changes not saved yet in {}", named(packages));
            ui.add(egui::Label::new(text).truncate()).on_hover_text(all.join("\n"));
        });
    }

    fn dialogs(&mut self) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let ctx = self.ctx.clone();
        let mut keep = true;
        let mut then: Option<Box<dyn FnOnce(&mut Self)>> = None;
        let shown = egui::Modal::new(egui::Id::unique("dialogo")).show(&ctx, |ui| {
            let room = ui.ctx().content_rect().width() - 60.0;
            ui.set_width(if let Dialog::Tool(f) = &dialog { f.width().min(room) } else { 440.0 });
            match &mut dialog {
                Dialog::Tool(form) => (keep, then) = self.tool_form(ui, form),
                Dialog::Dropped(d) => (keep, then) = self.drop_form(ui, d),
                Dialog::Error(e) => {
                    ui.heading(tr("Não deu certo", "Something went wrong"));
                    ui.label(e.as_str());
                    ui.add_space(6.0);
                    keep = !ui.add(theme::primary(tr("Fechar", "Close"))).clicked();
                }
                Dialog::Overwrite(task, path) => {
                    warning(ui, tr("⚠ Substituir arquivos?", "⚠ Replace files?"), tr("Já existem arquivos com os mesmos nomes no destino. Continuar substitui esses arquivos.", "Files with the same names already exist in the destination. Continuing replaces them."));
                    ui.add(egui::Label::new(muted(path.as_str())).truncate()).on_hover_text(path.as_str());
                    let tip = tr("Substitui agora e nas próximas extrações, sem perguntar. A pergunta volta em Opções.", "Replaces now and in the next extractions, without asking. The question can be turned back on in Options.");
                    match answer(ui, None, tip) {
                        Some(Answer::Cancel) => keep = false,
                        Some(a) => {
                            keep = false;
                            self.forget(a, |c| &mut c.warn_overwrite);
                            let mut t = task.clone();
                            if let Task::Extract(o) = &mut t {
                                o.overwrite = true;
                            }
                            then = Some(Box::new(move |s| s.run(t)));
                        }
                        None => {}
                    }
                }
                Dialog::Replace { edit, names, others } => {
                    let place = file_name(&edit.place);
                    let (title, text) = match names.len() {
                        1 => (tr("⚠ Substituir o arquivo?", "⚠ Replace the file?"), t!("{place} já tem um arquivo com este nome:", "{place} already has a file with this name:")),
                        n => (tr("⚠ Substituir os arquivos?", "⚠ Replace the files?"), t!("{place} já tem {n} arquivos com estes nomes:", "{place} already has {n} files with these names:")),
                    };
                    warning(ui, title, &text);
                    listed(ui, names);
                    let skip = others.then_some(tr("Deixa estes como estão e coloca só os outros.", "Leaves these as they are and adds only the others."));
                    let tip = tr("Substitui agora e nas próximas vezes, sem perguntar. A pergunta volta em Opções.", "Replaces now and from now on, without asking. The question can be turned back on in Options.");
                    match answer(ui, skip, tip) {
                        Some(Answer::Cancel) => keep = false,
                        Some(a) => {
                            keep = false;
                            let mut e = edit.clone();
                            if let Some(c) = &mut e.change {
                                c.existing = if a == Answer::Skip { Existing::Skip } else { Existing::Replace };
                            }
                            self.forget(a, |c| &mut c.warn_replace);
                            then = Some(Box::new(move |s| s.run(Task::Edit(e))));
                        }
                        None => {}
                    }
                }
                Dialog::Apply { packages, outside, quit } => {
                    let what = if *quit {
                        tr("Há alterações que ainda não foram gravadas. Se você fechar sem aplicar, elas se perdem.", "Some changes have not been saved yet. If you close without applying them, they are lost.")
                    } else {
                        tr(
                            "As alterações serão gravadas no arquivo original. Não é seguro mudar os arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                            "The changes will be written to the original file. It is not safe to change the original game files: the game may crash or not start at all. This is only recommended for mods.",
                        )
                    };
                    warning(ui, if *quit { tr("⚠ Aplicar as alterações antes de fechar?", "⚠ Apply the changes before closing?") } else { tr("⚠ Aplicar as alterações?", "⚠ Apply the changes?") }, what);
                    // O nome vem primeiro, porque o fim de um caminho longo não aparece.
                    let place = |p: &PathBuf| format!("{} · {}", file_name(p), p.parent().map(|d| d.display().to_string()).unwrap_or_default());
                    listed(ui, &packages.iter().map(place).collect::<Vec<_>>());
                    if self.cfg.backup_insert {
                        ui.label(muted(match &packages[..] {
                            [one] => t!("O original fica guardado ao lado dele, como {}.bak.", "The original is kept next to it, as {}.bak.", file_name(one)),
                            _ => tr("Cada original fica guardado ao lado dele, com .bak no nome.", "Each original is kept next to it, with .bak in the name.").into(),
                        }));
                    }
                    for p in outside.iter() {
                        let text = t!("{} foi mudado por outro programa depois que você começou. Aplicar passa por cima dessa mudança.", "{} was changed by another program after you started. Applying overwrites that change.", file_name(p));
                        ui.label(RichText::new(text).color(theme::now().danger));
                    }
                    if *quit {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.add(theme::primary(tr("Aplicar alterações", "Apply changes"))).clicked() {
                                keep = false;
                                then = Some(Box::new(|s| {
                                    s.quitting = true;
                                    s.apply_now();
                                }));
                            }
                            if ui.button(tr("Fechar sem aplicar", "Close without applying")).clicked() {
                                keep = false;
                                then = Some(Box::new(|s| s.leave()));
                            }
                            keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
                        });
                    } else {
                        let tip = tr("Aplica e não mostra mais este aviso. Ele volta em Opções.", "Applies and stops showing this warning. It can be turned back on in Options.");
                        match answer(ui, None, tip) {
                            Some(Answer::Cancel) => keep = false,
                            Some(a) => {
                                keep = false;
                                self.forget(a, |c| &mut c.warn_apply);
                                then = Some(Box::new(|s| s.apply_now()));
                            }
                            None => {}
                        }
                    }
                }
                Dialog::Warn(act, what, place, next) => {
                    let (title, text) = match act {
                        Act::Insert => (
                            tr("⚠ Inserir arquivos no pacote?", "⚠ Insert files into the package?"),
                            tr(
                                "Não é seguro inserir arquivos nos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to insert files into the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Create | Act::Edit => (
                            tr("⚠ Criar um arquivo no pacote?", "⚠ Create a file in the package?"),
                            tr(
                                "Não é seguro criar arquivos nos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to create files in the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Paste => (
                            tr("⚠ Colar itens no pacote?", "⚠ Paste items into the package?"),
                            tr(
                                "Não é seguro colar itens nos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to paste items into the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Move => (
                            tr("⚠ Recortar itens do pacote?", "⚠ Cut items from the package?"),
                            tr(
                                "Os itens saem do pacote quando forem colados. Não é seguro tirar itens dos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "The items leave the package once they are pasted. It is not safe to remove items from the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Delete => (
                            tr("⚠ Apagar itens do pacote?", "⚠ Delete items from the package?"),
                            tr(
                                "Não é seguro apagar itens dos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to delete items from the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Rename => (
                            tr("⚠ Renomear itens do pacote?", "⚠ Rename items in the package?"),
                            tr(
                                "Não é seguro renomear itens dos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to rename items in the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Read => (
                            tr("⚠ Corrigir as texturas do pacote?", "⚠ Fix the textures of the package?"),
                            tr(
                                "Não é seguro mudar os arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to change the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Bring => (
                            tr("⚠ Trazer itens para o pacote?", "⚠ Bring items into the package?"),
                            tr(
                                "Não é seguro adicionar itens aos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to add items to the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Model => (
                            tr("⚠ Pôr o modelo no pacote?", "⚠ Put the model in the package?"),
                            tr(
                                "Não é seguro adicionar ou trocar itens dos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to add or replace items in the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                        Act::Sound | Act::Tune => (
                            if *act == Act::Sound { tr("⚠ Adicionar sons ao pacote?", "⚠ Add sounds to the package?") } else { tr("⚠ Mudar sons do pacote?", "⚠ Change sounds in the package?") },
                            tr(
                                "Não é seguro mudar os sons dos arquivos originais do jogo: ele pode dar erro ou nem abrir. Isso só é recomendado em mods.",
                                "It is not safe to change sounds in the original game files: the game may crash or not start at all. This is only recommended for mods.",
                            ),
                        ),
                    };
                    warning(ui, title, text);
                    let mut at = file_name(place);
                    if let Next::Run(e) = &**next {
                        if let Some(c) = e.change.as_ref().filter(|c| !c.folder.is_empty()) {
                            at = format!("{at} › {}", c.folder.replace('/', " › "));
                        }
                    }
                    ui.label(muted(t!("{what} em {at}", "{what} in {at}")));
                    ui.label(muted(tr("O arquivo original só muda quando você aplicar as alterações.", "The original file only changes when you apply the changes.")));
                    let tip = tr("Continua e não mostra mais este aviso. Ele volta em Opções.", "Continues and stops showing this warning. It can be turned back on in Options.");
                    match answer(ui, None, tip) {
                        Some(Answer::Cancel) => keep = false,
                        Some(a) => {
                            keep = false;
                            self.forget(a, |c| &mut c.warn_insert);
                            let next = (**next).clone();
                            then = Some(Box::new(move |s| s.proceed(next)));
                        }
                        None => {}
                    }
                }
                Dialog::NewFile(n) => {
                    let (open, item) = self.new_file_form(ui, n);
                    keep = open;
                    if let Some(item) = item {
                        then = Some(Box::new(move |s| s.create(item)));
                    }
                }
                Dialog::Unsaved(after) => {
                    let names: Vec<String> = self.tabs.unsaved(after).iter().map(|e| e.name()).collect();
                    if let [name] = &names[..] {
                        ui.heading(t!("Salvar o que mudou em {name}?", "Save the changes in {name}?"));
                        ui.label(tr("O texto que está no editor ainda não foi salvo. Sem salvar, essa mudança se perde.", "The text in the editor has not been saved yet. If you do not save it, the change is lost."));
                    } else {
                        ui.heading(t!("Salvar o que mudou em {} arquivos?", "Save the changes in {} files?", names.len()));
                        ui.label(tr("Estes textos do editor ainda não foram salvos. Sem salvar, essas mudanças se perdem.", "These texts in the editor have not been saved yet. If you do not save them, the changes are lost."));
                        listed(ui, &names);
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let tip = tr("Ligue o Modo de edição", "Turn on Edit mode");
                        if ui.add_enabled(self.cfg.edit_mode, theme::primary(tr("Salvar", "Save"))).on_disabled_hover_text(tip).clicked() {
                            keep = false;
                            let after = after.clone();
                            then = Some(Box::new(move |s| s.save_all(after)));
                        }
                        if ui.button(tr("Não salvar", "Don't save")).clicked() {
                            keep = false;
                            let after = after.clone();
                            then = Some(Box::new(move |s| s.go_on(after)));
                        }
                        keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
                    });
                }
                Dialog::Recycle(e) => {
                    ui.heading(tr("Mover para a Lixeira?", "Move to the Recycle Bin?"));
                    let place = e.place.display();
                    ui.label(t!("{} em {place}", "{} in {place}", e.what));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary(tr("Mover para a Lixeira", "Move to the Recycle Bin"))).clicked() {
                            keep = false;
                            let t = Task::Edit(e.clone());
                            then = Some(Box::new(move |s| s.run(t)));
                        }
                        keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
                    });
                }
                Dialog::Notes { text, notes } => {
                    ui.heading(tr("Pronto, com observações", "Done, with notes"));
                    ui.label(text.as_str());
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for n in notes.iter() {
                            ui.label(muted(format!("• {n}")));
                        }
                    });
                    ui.add_space(6.0);
                    keep = !ui.add(theme::primary(tr("Fechar", "Close"))).clicked();
                }
                Dialog::Password { text, wrong, .. } => {
                    ui.heading(tr("Senha do pacote", "Package password"));
                    if *wrong {
                        ui.label(RichText::new(tr("Senha incorreta. Tente de novo.", "Wrong password. Try again.")).color(theme::now().danger));
                    }
                    let r = ui.add(egui::TextEdit::singleline(text).password(true).desired_width(f32::INFINITY));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if !r.has_focus() && !enter {
                        r.request_focus();
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if (ui.add_enabled(!text.is_empty(), theme::primary(tr("Continuar", "Continue"))).clicked() || enter) && !text.is_empty() {
                            keep = false;
                            then = Some(Box::new(|_| {}));
                        }
                        keep &= !ui.button(tr("Cancelar", "Cancel")).clicked();
                    });
                }
                Dialog::Create(n) => {
                    let (go, browse) = create_form(ui, n);
                    if browse {
                        let output = n.output.clone();
                        then = Some(Box::new(move |s| {
                            s.pick(move || {
                                let d = rfd::FileDialog::new().set_title(tr("Salvar pacote como", "Save package as")).set_file_name(output.file_name()?.to_string_lossy());
                                let p = d.set_directory(output.parent()?).save_file()?;
                                Some(Msg::Picked(Some(Pick::Output(p))))
                            });
                        }));
                    }
                    if let Some(go) = go {
                        keep = false;
                        if go {
                            let t = Task::Create(rustyrar_core::CreateOptions {
                                inputs: n.inputs.clone(),
                                output_path: n.output.clone(),
                                format: n.format,
                                level: n.level,
                                password: (!n.password.is_empty() && n.format.supports_encryption()).then(|| n.password.clone()),
                                threads: 0,
                            });
                            then = Some(Box::new(move |s| s.run(t)));
                        }
                    }
                }
                Dialog::Settings { shell: on } => {
                    ui.heading(tr("Opções", "Options"));
                    // Numa janela baixa, as opções rolam e o botão Fechar continua à vista.
                    let most = ui.ctx().content_rect().height() - 120.0;
                    egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).show(ui, |ui| {
                        let mut changed = false;
                        egui::Grid::new("preferencias").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                            ui.label(tr("Idioma", "Language"));
                            let system = if lang::system_is_brazilian() { "Português" } else { "English" };
                            let auto = t!("Automático ({system})", "Automatic ({system})");
                            let names = [(Language::Automatico, auto.as_str()), (Language::Portugues, "Português (Brasil)"), (Language::Ingles, "English")];
                            changed |= choice(ui, "idioma", &mut self.cfg.language, &names);
                            ui.end_row();
                            ui.label(tr("Tema", "Theme"));
                            let names = [
                                (Theme::Roxo, tr("Roxo escuro", "Dark purple")),
                                (Theme::Escuro, tr("Escuro", "Dark")),
                                (Theme::AzulEscuro, tr("Azul escuro", "Dark blue")),
                                (Theme::LaranjaEscuro, tr("Laranja escuro", "Dark orange")),
                                (Theme::Branco, tr("Branco", "White")),
                            ];
                            changed |= choice(ui, "tema", &mut self.cfg.theme, &names);
                            ui.end_row();
                            ui.label(tr("Filtros e busca", "Filters and search"));
                            let names = [
                                (false, tr("Sem foco: no pacote inteiro", "No focus: whole package")),
                                (true, tr("Com foco: só na pasta aberta", "Focus: open folder only")),
                            ];
                            changed |= choice(ui, "foco", &mut self.cfg.focus, &names);
                            ui.end_row();
                            ui.label(tr("Limite dos scripts do BO2", "BO2 script limit"));
                            let names = [
                                (Scripts::Vanilla, tr("Vanilla: 64 KB, como no jogo", "Vanilla: 64 KB, like the game")),
                                (Scripts::Modern, tr("Modern: sem limite", "Modern: no limit")),
                            ];
                            changed |= choice(ui, "limite", &mut self.cfg.scripts, &names);
                            ui.end_row();
                        });
                        if changed {
                            then = Some(Box::new(|s| s.settings_changed()));
                        }
                        ui.add_space(4.0);
                        let mode = tr("Modo de edição: inserir, criar, editar, renomear, apagar, copiar, colar, desfazer", "Edit mode: insert, create, edit, rename, delete, copy, paste, undo");
                        if ui.checkbox(&mut self.cfg.edit_mode, mode).changed() {
                            then = Some(Box::new(|s| s.edit_mode_changed()));
                        }
                        let mut save = ui.checkbox(&mut self.cfg.autocomplete, tr("Autocompletar no editor: a tecla Tab confirma a sugestão", "Autocomplete in the editor: the Tab key accepts the suggestion")).changed();
                        ui.add_space(4.0);
                        ui.label(tr("Avisar antes de:", "Warn before:"));
                        ui.indent("avisos", |ui| {
                            for (on, text) in [
                                (&mut self.cfg.warn_insert, tr("Inserir, criar, renomear, colar, recortar ou apagar itens de um pacote", "Inserting, creating, renaming, pasting, cutting or deleting items in a package")),
                                (&mut self.cfg.warn_replace, tr("Substituir itens de um pacote que têm o mesmo nome", "Replacing items in a package that have the same name")),
                                (&mut self.cfg.warn_apply, tr("Aplicar as alterações no arquivo original", "Applying the changes to the original file")),
                                (&mut self.cfg.warn_overwrite, tr("Substituir arquivos do disco ao extrair", "Replacing files on the disk when extracting")),
                            ] {
                                save |= ui.checkbox(on, text).changed();
                            }
                        });
                        let copy = tr("Guardar uma cópia do original (.bak) ao aplicar", "Keep a copy of the original (.bak) when applying");
                        if save | ui.checkbox(&mut self.cfg.backup_insert, copy).changed() {
                            self.cfg.save();
                        }
                        if cfg!(windows) {
                            ui.add_space(4.0);
                            let r = ui.checkbox(on, tr("Integrar ao Explorer do Windows", "Integrate with Windows Explorer"));
                            let about = tr(
                                "Abre .ff, .iwd, .ipak, .sabs e .sabl com dois cliques e adiciona o grupo CODRAR ao menu do botão direito. Associações que já existem são mantidas.",
                                "Opens .ff, .iwd, .ipak, .sabs and .sabl with a double click and adds the CODRAR group to the right-click menu. Existing associations are kept.",
                            );
                            ui.label(muted(about).small());
                            if r.changed() {
                                if let Err(e) = shell::set(*on) {
                                    keep = false;
                                    let text = t!("Não foi possível mudar a integração: {e}", "The integration could not be changed: {e}");
                                    then = Some(Box::new(move |s| s.dialog = Some(Dialog::Error(text))));
                                }
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new(concat!("CODRAR ", env!("CARGO_PKG_VERSION"))).strong());
                        ui.label(tr("Criado por AndreTOQU3", "Created by AndreTOQU3"));
                        let credits = tr(
                            "Baseado no Rustyrar 0.3.1, de Sujalx7 (MIT). Os pacotes .ff são lidos e regravados com o OpenAssetTools (GPL-3.0) e os scripts são compilados e descompilados com o GSC Tool, de xensik (GPL-3.0). Por isso o CODRAR é distribuído sob a GPL-3.0.",
                            "Based on Rustyrar 0.3.1, by Sujalx7 (MIT). The .ff packages are read and rewritten with OpenAssetTools (GPL-3.0) and scripts are compiled and decompiled with GSC Tool, by xensik (GPL-3.0). For that reason CODRAR is distributed under the GPL-3.0.",
                        );
                        ui.label(muted(credits).small());
                    });
                    ui.add_space(6.0);
                    keep &= !ui.add(theme::primary(tr("Fechar", "Close"))).clicked();
                }
            }
        });
        if shown.should_close() && !self.picking {
            keep = false;
        }
        if keep {
            self.dialog = Some(dialog);
        } else if let (Dialog::Password { wait, text, .. }, true) = (dialog, then.is_some()) {
            return self.password_entered(wait, text);
        }
        if let Some(f) = then {
            f(self);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Ok,
    Skip,
    Cancel,
    /// Seguir em frente e não perguntar mais.
    Forget,
}

fn warning(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.heading(RichText::new(title).color(theme::now().danger));
    ui.label(text);
}

fn listed(ui: &mut egui::Ui, names: &[String]) {
    let height = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical().max_height(220.0).min_scrolled_height(220.0).show_rows(ui, height, names.len(), |ui, rows| {
        for n in &names[rows] {
            ui.add(egui::Label::new(muted(n.as_str())).truncate()).on_hover_text(n.as_str());
        }
    });
}

/// Os botões de todas as janelas de aviso. `skip` e `forget` são as dicas dos que explicam mais.
fn answer(ui: &mut egui::Ui, skip: Option<&str>, forget: &str) -> Option<Answer> {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let mut out = None;
        if ui.add(theme::primary("OK")).clicked() {
            out = Some(Answer::Ok);
        }
        if let Some(tip) = skip {
            if ui.button(tr("Pular", "Skip")).on_hover_text(tip).clicked() {
                out = Some(Answer::Skip);
            }
        }
        if ui.button(tr("Cancelar", "Cancel")).clicked() {
            out = Some(Answer::Cancel);
        }
        if ui.button(tr("Não lembrar novamente", "Don't remind me again")).on_hover_text(forget).clicked() {
            out = Some(Answer::Forget);
        }
        out
    })
    .inner
}

/// Lista de escolha. Devolve se a opção mudou.
pub fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, value: &mut T, names: &[(T, &str)]) -> bool {
    let before = *value;
    let now = names.iter().find(|n| n.0 == before).map_or("", |n| n.1);
    egui::ComboBox::from_id_salt(id).width(260.0).selected_text(now).show_ui(ui, |ui| {
        for (v, name) in names {
            ui.selectable_value(value, *v, *name);
        }
    });
    *value != before
}

/// Devolve se deve criar ou cancelar, e se é para escolher outro destino.
fn create_form(ui: &mut egui::Ui, n: &mut NewArchive) -> (Option<bool>, bool) {
    let mut out = None;
    ui.heading(tr("Compactar", "Compress"));
    let what = if n.inputs.len() == 1 { n.inputs[0].display().to_string() } else { t!("{} itens", "{} items", n.inputs.len()) };
    ui.add(egui::Label::new(muted(what)).truncate());
    ui.add_space(4.0);
    let mut browse = false;
    ui.horizontal(|ui| {
        browse = ui.button(tr("Destino…", "Destination…")).clicked();
        ui.add(egui::Label::new(n.output.file_name().unwrap_or_default().to_string_lossy()).truncate()).on_hover_text(n.output.display().to_string());
    });
    egui::Grid::new("opcoes").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label(tr("Formato", "Format"));
        let before = n.format;
        egui::ComboBox::from_id_salt("formato").selected_text(n.format.label()).show_ui(ui, |ui| {
            for f in FORMATS {
                ui.selectable_value(&mut n.format, f, f.label());
            }
        });
        if n.format != before {
            let name = n.output.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let stem = name.strip_suffix(&format!(".{}", before.extension())).unwrap_or(&name).to_owned();
            n.output.set_file_name(format!("{stem}.{}", n.format.extension()));
        }
        ui.end_row();
        ui.label(tr("Compressão", "Compression"));
        let level = levels().iter().find(|l| l.0 == n.level).map_or("", |l| l.1);
        egui::ComboBox::from_id_salt("nivel").selected_text(level).show_ui(ui, |ui| {
            for (l, t) in levels() {
                ui.selectable_value(&mut n.level, l, t);
            }
        });
        ui.end_row();
        ui.label(tr("Senha", "Password"));
        ui.add_enabled(n.format.supports_encryption(), egui::TextEdit::singleline(&mut n.password).password(true).hint_text(tr("Opcional (ZIP e 7Z)", "Optional (ZIP and 7Z)")));
        ui.end_row();
    });
    let exists = n.output.exists();
    if exists {
        ui.label(RichText::new(tr("Já existe um arquivo com esse nome. Ele será substituído.", "A file with that name already exists. It will be replaced.")).color(theme::now().danger));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.add(theme::primary(if exists { tr("Substituir", "Replace") } else { tr("Criar", "Create") })).clicked() {
            out = Some(true);
        }
        if ui.button(tr("Cancelar", "Cancel")).clicked() {
            out = Some(false);
        }
    });
    (out, browse)
}

fn checkers(p: &egui::Painter, rect: egui::Rect) {
    const S: f32 = 10.0;
    if !rect.is_positive() {
        return;
    }
    p.rect_filled(rect, 0.0, Color32::from_gray(70));
    let (cols, rows) = ((rect.width() / S).ceil() as i32, (rect.height() / S).ceil() as i32);
    for y in 0..rows {
        for x in (y % 2..cols).step_by(2) {
            let a = rect.min + vec2(x as f32 * S, y as f32 * S);
            p.rect_filled(egui::Rect::from_min_size(a, vec2(S, S)).intersect(rect), 0.0, Color32::from_gray(100));
        }
    }
}
