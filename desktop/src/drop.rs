//! Arquivos arrastados para a janela. Qualquer tipo serve: um pacote abre, e o resto entra no pacote aberto, troca o
//! item escolhido ou só aparece na prévia.
use crate::app::{App, Dialog, Kind, file_name};
use crate::edit::{Act, Edit};
use crate::theme;
use crate::views::muted;
use eframe::egui::{self, Align2, vec2};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::{ArchiveFormat, ChangeOptions};
use std::path::{Path, PathBuf};

pub struct Dropped {
    files: Vec<PathBuf>,
    /// O item escolhido na lista, que pode dar lugar ao arquivo.
    swap: Option<String>,
    /// Os arquivos podem entrar no pacote aberto.
    fits: bool,
}

#[derive(Clone, Copy)]
enum Choice {
    Swap,
    Insert,
    Open,
    Load,
    Compress,
}

fn stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |x| x.0).to_lowercase()
}

fn kind(p: &Path) -> Kind {
    if p.is_dir() { Kind::Folder } else { Kind::of(&file_name(p)) }
}

type Then = Option<Box<dyn FnOnce(&mut App)>>;

impl App {
    pub fn dropped(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() || self.dialog.is_some() || self.job.is_some() {
            return;
        }
        let package = |p: &PathBuf| kind(p) == Kind::Package;
        if self.doc.is_none() || self.loading.is_some() {
            return match &files[..] {
                [one] if one.is_dir() => self.load_folder(files),
                [one] => self.open(one.clone()),
                _ => self.dialog = Some(Dialog::Dropped(Dropped { files, swap: None, fits: false })),
            };
        }
        // Um pacote solto sozinho é aberto.
        if let ([one], true) = (&files[..], files.iter().all(package)) {
            return self.open(one.clone());
        }
        let swap = self.swapped(&files);
        let fits = self.fits(&files);
        // Uma pasta sozinha sempre pergunta: a pessoa pode querer só ver o que há nela.
        let folder = matches!(&files[..], [one] if one.is_dir());
        if self.cfg.edit_mode && swap.is_none() && !folder && (fits || !self.editable()) {
            return self.insert(files, self.insert_folder());
        }
        self.dialog = Some(Dialog::Dropped(Dropped { files, swap, fits }));
    }

    /// Se os arquivos têm lugar no pacote aberto.
    fn fits(&self, files: &[PathBuf]) -> bool {
        let Some(d) = self.doc.as_ref().filter(|_| self.editable()) else { return false };
        match d.listing.format {
            // Um banco de sons só troca os que ele já tem.
            ArchiveFormat::SoundBank => {
                let have = |p: &PathBuf| p.is_dir() || d.listing.entries.iter().any(|e| stem(&e.path) == stem(&file_name(p)));
                files.iter().all(have)
            }
            ArchiveFormat::FastFile | ArchiveFormat::Ipak => !files.iter().all(|p| kind(p) == Kind::Package),
            _ => true,
        }
    }

    /// O item escolhido na lista, se um arquivo do mesmo tipo e com outro nome foi solto.
    fn swapped(&self, files: &[PathBuf]) -> Option<String> {
        let (d, [one]) = (self.doc.as_ref().filter(|_| self.editable() && self.panel.is_none())?, files) else { return None };
        let row = self.rows.iter().find(|r| self.selected.contains(&r.path)).filter(|r| self.selected.len() == 1 && !r.empty)?;
        let same = match kind(one) {
            Kind::Image => row.kind == Kind::Image,
            Kind::Audio => row.kind == Kind::Audio,
            _ => one.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb")) && self.fast_file() && row.path.starts_with("xmodel/"),
        };
        // Com o mesmo nome de um item, já se sabe o lugar dele.
        let known = d.listing.entries.iter().any(|e| Kind::of(&e.path) == row.kind && stem(&e.path) == stem(&file_name(one)));
        (same && !known).then(|| row.path.clone())
    }

    /// Põe o arquivo no lugar de um item, com o nome dele.
    fn swap_item(&mut self, file: PathBuf, item: String) {
        if let Some(name) = item.strip_prefix("xmodel/") {
            return self.model_from(file, None, Some(name.trim_end_matches(".json").to_owned()));
        }
        let Some(d) = &self.doc else { return };
        let own = item.rsplit_once('.').map_or("", |x| x.1).to_owned();
        let ext = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let place = format!("{}.{ext}", item.strip_suffix(&format!(".{own}")).unwrap_or(&item));
        // Fora dos formatos do jogo, um arquivo de outro tipo fica com a extensão dele, e o antigo sai.
        let plain = !matches!(d.listing.format, ArchiveFormat::SoundBank | ArchiveFormat::FastFile | ArchiveFormat::Ipak) && !d.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iwd"));
        let remove = if plain && !own.eq_ignore_ascii_case(&ext) { vec![item.clone()] } else { Vec::new() };
        let mut e = Edit::new(Act::Insert, crate::edit::counted(std::slice::from_ref(&item)), &d.path);
        e.change = Some(ChangeOptions { archive: d.path.clone(), placed: vec![(file, place)], remove, exact: true, password: d.password.clone(), ..Default::default() });
        self.warn(e);
    }

    /// A janela que pergunta o que fazer com o que foi solto.
    pub fn drop_form(&mut self, ui: &mut egui::Ui, d: &Dropped) -> (bool, Then) {
        let place = self.doc.as_ref().map(|x| file_name(&x.path)).unwrap_or_default();
        let one = if let [one] = &d.files[..] { Some(one) } else { None };
        ui.heading(one.map_or_else(|| t!("O que fazer com estes {} arquivos?", "What to do with these {} files?", d.files.len()), |p| t!("O que fazer com {}?", "What to do with {}?", file_name(p))));
        ui.add_space(6.0);
        let mut rows: Vec<(Choice, String, &str)> = Vec::new();
        if let Some(item) = &d.swap {
            rows.push((Choice::Swap, t!("Trocar {}", "Replace {}", file_name(Path::new(item))), tr("O arquivo entra no lugar do item escolhido na lista, com o nome dele.", "The file takes the place of the item chosen in the list, under its name.")));
        }
        if d.fits {
            let sound = self.fast_file() && d.files.iter().all(|p| kind(p) == Kind::Audio);
            let tip = if sound { tr("O áudio vira um som novo do jogo, e você escolhe o nome e o volume.", "The audio becomes a new game sound, and you choose its name and volume.") } else { tr("Entra na pasta que está aberta no pacote.", "Goes into the folder that is open in the package.") };
            rows.push((Choice::Insert, t!("Colocar em {place}", "Put into {place}"), tip));
        }
        match one {
            Some(p) if p.is_dir() => rows.push((Choice::Load, tr("Carregar a pasta", "Load the folder").into(), tr("Mostra tudo o que há nela.", "Shows everything in it."))),
            Some(_) => rows.push((Choice::Open, tr("Só abrir", "Just open").into(), tr("Mostra o arquivo na prévia, sem mudar nada.", "Shows the file in the preview, without changing anything."))),
            None => rows.push((Choice::Load, tr("Abrir todos juntos", "Open all together").into(), tr("Mostra tudo o que há neles. As texturas de um servem para os outros.", "Shows everything in them. The textures of one work for the others."))),
        }
        if self.doc.is_none() {
            rows.push((Choice::Compress, tr("Compactar…", "Compress…").into(), tr("Cria um ZIP ou outro pacote com eles.", "Creates a ZIP or another package with them.")));
        }
        let mut chosen = None;
        for (i, (choice, label, tip)) in rows.iter().enumerate() {
            let button = if i == 0 { theme::primary(label) } else { egui::Button::new(label.as_str()) };
            if ui.add(button.min_size(vec2(ui.available_width(), 32.0)).truncate()).clicked() {
                chosen = Some(*choice);
            }
            ui.label(muted(*tip).small());
            ui.add_space(4.0);
        }
        if let (Some(doc), false) = (&self.doc, d.fits || d.swap.is_some()) {
            if doc.listing.format == ArchiveFormat::SoundBank {
                ui.label(muted(tr("Para trocar um som deste pacote, escolha o som na lista e solte o áudio de novo. Sons novos entram pelo .ff do mod.", "To replace a sound in this package, choose it in the list and drop the audio again. New sounds go in through the mod's .ff.")));
            }
        }
        if !self.cfg.edit_mode && (d.fits || d.swap.is_some()) {
            ui.label(muted(tr("Colocar ou trocar liga o Modo de edição.", "Putting in or replacing turns on Edit mode.")));
        }
        ui.add_space(4.0);
        let keep = !ui.button(tr("Cancelar", "Cancel")).clicked() && chosen.is_none();
        let Some(choice) = chosen else { return (keep, None) };
        let (files, swap) = (d.files.clone(), d.swap.clone());
        let then: Then = Some(Box::new(move |s: &mut App| {
            if matches!(choice, Choice::Swap | Choice::Insert) && !s.cfg.edit_mode {
                s.cfg.edit_mode = true;
                s.edit_mode_changed();
            }
            match (choice, swap) {
                (Choice::Swap, Some(item)) => s.swap_item(files[0].clone(), item),
                (Choice::Swap | Choice::Insert, _) => s.insert(files, s.insert_folder()),
                (Choice::Open, _) => s.open(files[0].clone()),
                (Choice::Load, _) => s.load_folder(files),
                (Choice::Compress, _) => s.new_archive(files),
            }
        }));
        (false, then)
    }

    /// Enquanto os arquivos estão sobre a janela, ela diz o que vai acontecer.
    pub fn hovering(&mut self) {
        let n = self.ctx.input(|i| i.raw.hovered_files.len());
        if n == 0 {
            return;
        }
        let busy = self.dialog.is_some() || self.job.is_some();
        let text = match &self.doc {
            _ if busy => tr("Termine o que está na tela antes de soltar arquivos", "Finish what is on the screen before dropping files").to_owned(),
            Some(d) if self.editable() => t!("Solte para abrir ou colocar em {}", "Drop to open or put into {}", file_name(&d.path)),
            _ => tr("Solte para abrir", "Drop to open").to_owned(),
        };
        let screen = self.ctx.content_rect();
        let p = self.ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("soltar")));
        p.rect_filled(screen, 0.0, theme::now().bg.gamma_multiply(0.85));
        p.rect_stroke(screen.shrink(14.0), 12.0, egui::Stroke::new(3.0, theme::now().accent), egui::StrokeKind::Inside);
        p.text(screen.center(), Align2::CENTER_CENTER, text, egui::FontId::proportional(24.0), theme::now().text);
    }
}
