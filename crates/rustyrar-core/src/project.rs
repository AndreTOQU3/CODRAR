//! Pacotes do jogo feitos do zero e projetos de mod: uma pasta com os arquivos soltos, que vira os pacotes prontos.
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use codrar_formats::fastfile::{self as ff, Game};
use codrar_formats::lang::tr;
use codrar_formats::{ipak, t};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::RustyRarError;
use crate::change::{ChangeOptions, ChangeSummary, Staged, beside, change_package, extension, is_picture, is_sound, swap, to_iwi};
use crate::formats::cod_fmt;
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};
use crate::sounds::{NewSound, Play};
use crate::tools::TempDir;

fn refuse<T>(m: impl Into<String>) -> Result<T, RustyRarError> {
    Err(RustyRarError::Other(m.into()))
}

/// Um .ff só pode ter um nome que o jogo e as ferramentas entendam.
pub fn package_name(name: &str) -> Result<(), RustyRarError> {
    let good = |c: u8| c.is_ascii_alphanumeric() || b"_-.".contains(&c);
    if name.is_empty() || name.len() > 60 || !name.bytes().all(good) || name.starts_with('.') || name.ends_with('.') {
        return refuse(tr("O nome do pacote só pode ter letras sem acento, números, _ e -.", "The package name can only have unaccented letters, numbers, _ and -."));
    }
    Ok(())
}

/// Cria um .ff, .ipak ou .iwd sem nenhum item. Um arquivo que já exista é substituído.
pub fn create_blank(path: &Path, game: Game) -> Result<(), RustyRarError> {
    let path = std::path::absolute(path)?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
    package_name(&name)?;
    fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let staged = Staged::new(beside(&path, &format!(".codrar-{}", std::process::id())));
    match (extension(&path.to_string_lossy()).as_str(), game) {
        ("ff", _) => ff::blank(game, &name, &staged.0)?,
        ("ipak", Game::BlackOps2) => ipak::blank(&staged.0)?,
        // Só o fim de um ZIP, que é um ZIP sem arquivos.
        ("iwd", Game::WorldAtWar | Game::BlackOps) => fs::write(&staged.0, [&b"PK\x05\x06"[..], &[0; 18]].concat())?,
        ("ipak", _) => return refuse(tr("Só o Black Ops II usa .ipak. No World at War e no Black Ops, as imagens ficam no .iwd.", "Only Black Ops II uses .ipak. In World at War and Black Ops, images are in the .iwd.")),
        _ => return refuse(tr("Dá para criar do zero arquivos .ff e .ipak.", "Only .ff and .ipak files can be created from scratch.")),
    }
    cod_fmt::close();
    swap(&path, &staged.0, false)?;
    pending::set(&path, None);
    Ok(())
}

/// Monta um pacote com os arquivos dados, a partir de outro ou do zero. O destino só muda se tudo der certo.
pub fn build_package(output: &Path, game: Game, base: Option<&Path>, change: ChangeOptions, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<ChangeSummary, RustyRarError> {
    let output = std::path::absolute(output)?;
    let dir = TempDir::new()?;
    // No BO2, o nome do arquivo faz parte da cifra: ele é montado já com o nome certo.
    let work = dir.path().join(output.file_name().unwrap_or_default());
    match base {
        Some(b) => copy(&pending::live(b), &work)?,
        None => create_blank(&work, game)?,
    }
    let summary = change_package(&ChangeOptions { archive: work.clone(), backup: false, into: None, game: Some(game), ..change }, tracker, cancel)?;
    cod_fmt::close();
    place(&work, &output)?;
    pending::set(&output, None);
    Ok(summary)
}

/// Copia um arquivo do mod de base, que pode estar marcado como somente leitura.
fn copy(from: &Path, to: &Path) -> Result<(), RustyRarError> {
    fs::copy(from, to)?;
    let mut p = fs::metadata(to)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    p.set_readonly(false);
    Ok(fs::set_permissions(to, p)?)
}

/// Põe um arquivo pronto no destino, sem deixar um pela metade se faltar espaço.
fn place(from: &Path, to: &Path) -> Result<(), RustyRarError> {
    fs::create_dir_all(to.parent().unwrap_or(Path::new("")))?;
    let staged = Staged::new(beside(to, &format!(".codrar-{}", std::process::id())));
    fs::copy(from, &staged.0)?;
    swap(to, &staged.0, false)?;
    Ok(())
}

/// O arquivo que guarda as escolhas de um projeto, dentro da pasta dele.
pub const FILE: &str = "codrar.json";

/// Um projeto de mod. Os caminhos podem ser relativos à pasta do projeto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub game: Game,
    /// Nome dos pacotes, sem a extensão.
    pub name: String,
    /// Pasta que recebe os pacotes prontos.
    pub output: PathBuf,
    /// Pasta de um mod pronto que este completa. Os itens dele continuam nos pacotes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<PathBuf>,
    /// Como tocam os sons novos, pelo caminho de cada arquivo no projeto. Os que faltam usam as escolhas de `NewSound::of`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, Voice>,
}

/// As escolhas para um som novo do projeto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    pub name: String,
    pub streamed: bool,
    #[serde(flatten)]
    pub play: Play,
}

/// Pasta dos áudios que o jogo ainda não tem. No BO2, todo áudio do projeto é um som novo.
pub const NEW_SOUNDS: [&str; 2] = ["sons_novos", "new_sounds"];

/// Os pacotes que um projeto montou.
#[derive(Debug, Clone, Default)]
pub struct Built {
    pub packages: Vec<(PathBuf, ChangeSummary)>,
    /// Arquivos do mod de base que foram copiados como estão.
    pub copied: u64,
    /// Os bancos e .iwd com o áudio dos sons novos.
    pub companions: Vec<PathBuf>,
    pub notes: Vec<String>,
    pub elapsed_ms: u64,
}

/// O que cada arquivo do projeto vira.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Itens do .ff: arquivo e lugar.
    pub zone: Vec<(PathBuf, String)>,
    /// Imagens do .ipak ou do .iwd.
    pub images: Vec<(PathBuf, String)>,
    /// Sons do .iwd, que trocam os do jogo.
    pub sounds: Vec<(PathBuf, String)>,
    /// Sons que ainda não existem no jogo.
    pub new: Vec<(PathBuf, String)>,
    /// Arquivos que não viram item nenhum, como anotações. Eles não impedem o resto de ser montado.
    pub left: Vec<String>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.zone.is_empty() && self.images.is_empty() && self.sounds.is_empty() && self.new.is_empty()
    }

    /// Avisa quais arquivos da pasta não entram em pacote nenhum.
    pub fn left_out(&self) -> Option<String> {
        const SHOWN: usize = 5;
        let mut names = self.left.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
        if self.left.len() > SHOWN {
            names += &t!(" e mais {}", " and {} more", self.left.len() - SHOWN);
        }
        (!self.left.is_empty()).then(|| {
            t!(
                "Ficam de fora, porque não são de um tipo que entra no .ff deste jogo: {names}. Se for um item do mod, guarde o arquivo na pasta do tipo dele, como materials ou weapons.",
                "Left out, because they are not of a type that goes into this game's .ff: {names}. If one is a mod item, keep the file in the folder of its type, like materials or weapons."
            )
        })
    }
}

impl Project {
    pub fn load(dir: &Path) -> Result<Self, RustyRarError> {
        let text = fs::read_to_string(dir.join(FILE))?;
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| RustyRarError::Other(t!("O arquivo {FILE} do projeto não pôde ser lido: {e}", "The project's {FILE} file could not be read: {e}")))
    }

    pub fn save(&self, dir: &Path) -> Result<(), RustyRarError> {
        let text = serde_json::to_string_pretty(self).map_err(|e| RustyRarError::Other(e.to_string()))?;
        fs::create_dir_all(dir)?;
        Ok(fs::write(dir.join(FILE), text + "\n")?)
    }

    /// Os arquivos da pasta, separados pelo pacote em que entram. Ficam de fora o destino, a base e o que está escondido.
    pub fn plan(&self, dir: &Path) -> Result<Plan, RustyRarError> {
        let dir = std::path::absolute(dir)?;
        let away: Vec<PathBuf> = std::iter::once(&self.output).chain(&self.base).map(|p| std::path::absolute(dir.join(p))).collect::<Result<_, _>>()?;
        let hidden = |e: &walkdir::DirEntry| e.depth() > 0 && e.file_name().to_string_lossy().starts_with('.');
        let mut plan = Plan::default();
        let walk = WalkDir::new(&dir).sort_by_file_name().into_iter().filter_entry(|e| !hidden(e) && (e.depth() == 0 || !away.iter().any(|a| a == e.path())));
        for e in walk {
            let e = e.map_err(std::io::Error::from)?;
            let path = e.path();
            let Ok(rel) = path.strip_prefix(&dir) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let name = rel.rsplit('/').next().unwrap_or(&rel).to_lowercase();
            // Os pacotes prontos e as cópias deles não são matéria-prima.
            let pack = matches!(extension(&name).as_str(), "ff" | "ipak" | "iwd" | "sabs" | "sabl" | "bak" | "zone");
            if !e.file_type().is_file() || pack || rel == FILE || matches!(name.as_str(), "desktop.ini" | "thumbs.db") {
                continue;
            }
            let ext = extension(&rel);
            if is_sound(&ext) {
                let first = rel.split('/').next().unwrap_or_default();
                let new = self.game == Game::BlackOps2 || NEW_SOUNDS.iter().any(|n| n.eq_ignore_ascii_case(first));
                if new { &mut plan.new } else { &mut plan.sounds }.push((path.to_owned(), rel));
            } else if !cod_fmt::zone_fits(self.game, &rel) {
                plan.left.push(rel);
            } else {
                if is_picture(&ext) {
                    plan.images.push((path.to_owned(), rel.clone()));
                }
                plan.zone.push((path.to_owned(), cod_fmt::zone_path(self.game, &rel)));
            }
        }
        Ok(plan)
    }

    /// Os sons novos do projeto, com as escolhas guardadas ou as de partida.
    pub fn new_sounds(&self, plan: &Plan) -> Result<Vec<(String, NewSound)>, RustyRarError> {
        let one = |(file, rel): &(PathBuf, String)| {
            let sound = match self.sounds.get(rel) {
                Some(v) => NewSound { file: file.clone(), name: v.name.clone(), streamed: v.streamed, play: v.play.clone() },
                None => NewSound::of(file)?.0,
            };
            Ok((rel.clone(), sound))
        };
        plan.new.par_iter().map(one).collect()
    }

    /// Monta os pacotes na pasta de destino.
    pub fn build(&self, dir: &Path, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Built, RustyRarError> {
        let started = Instant::now();
        package_name(&self.name)?;
        let dir = std::path::absolute(dir)?;
        let output = std::path::absolute(dir.join(&self.output))?;
        if output == dir {
            return refuse(tr("Escolha para o destino uma pasta diferente da do projeto.", "Choose a destination other than the project folder."));
        }
        let base = self.base.as_ref().map(|b| std::path::absolute(dir.join(b))).transpose()?;
        if let Some(b) = &base {
            if !b.is_dir() {
                return refuse(t!("A pasta do mod de base não existe: {}", "The base mod folder does not exist: {}", b.display()));
            }
            let real = |p: &Path| fs::canonicalize(p).ok();
            if real(b).is_some() && real(b) == real(&output) {
                return refuse(tr("O destino não pode ser a pasta do mod de base, que precisa continuar como está.", "The destination cannot be the base mod folder, which has to stay as it is."));
            }
        }
        tracker.set_current_file(tr("Lendo a pasta do projeto", "Reading the project folder"));
        let mut plan = self.plan(&dir)?;
        if plan.is_empty() {
            if let Some(left) = plan.left_out() {
                return refuse(left);
            }
            return refuse(tr("O projeto ainda não tem arquivos. Coloque na pasta dele os scripts, imagens, sons e outros itens do mod.", "The project has no files yet. Put the mod's scripts, images, sounds and other items in its folder."));
        }
        let bo2 = self.game == Game::BlackOps2;
        let converted = TempDir::new()?;
        if bo2 && !plan.images.is_empty() {
            // O .ff guarda o código do conteúdo de cada imagem: ela precisa entrar igual nos dois pacotes.
            tracker.set_current_file(tr("Convertendo as imagens", "Converting the images"));
            let old = base.as_ref().map(|b| b.join(format!("{}.ipak", self.name))).filter(|p| p.is_file());
            let list = old.as_ref().map(|p| ipak::list(p)).transpose()?.unwrap_or_default();
            let made = plan.images.par_iter().enumerate().map(|(i, (file, rel))| -> Result<(PathBuf, PathBuf), RustyRarError> {
                cancel.check()?;
                let name = bare(rel);
                let hash = ipak::name_hash(&name[..name.len() - extension(&name).len() - 1]);
                let like = old.as_ref().and_then(|p| ipak::read(p, list.iter().find(|e| e.name_hash == hash)?).ok());
                let to = converted.path().join(format!("{i}.iwi"));
                fs::write(&to, to_iwi(rel, &fs::read(file)?, 27, like.as_deref())?)?;
                Ok((file.clone(), to))
            });
            let made: HashMap<PathBuf, PathBuf> = made.collect::<Result<_, _>>()?;
            for (file, _) in plan.images.iter_mut().chain(&mut plan.zone) {
                if let Some(to) = made.get(file) {
                    file.clone_from(to);
                }
            }
        }
        let mut todo: Vec<(&str, Vec<(PathBuf, String)>)> = Vec::new();
        if bo2 {
            todo.push(("ipak", plan.images.iter().map(|(p, rel)| (p.clone(), bare(rel).to_owned())).collect()));
        } else {
            let under = |folder: &str, (p, rel): &(PathBuf, String)| {
                let there = rel.split_once('/').filter(|x| x.0.trim_end_matches('s').eq_ignore_ascii_case(folder.trim_end_matches('s')));
                (p.clone(), format!("{folder}/{}", there.map_or(rel.as_str(), |x| x.1)))
            };
            todo.push(("iwd", plan.images.iter().map(|x| under("images", x)).chain(plan.sounds.iter().map(|x| under("sound", x))).collect()));
        }
        todo.push(("ff", plan.zone.clone()));
        todo.retain(|t| !t.1.is_empty());

        // Tudo é montado à parte. O destino só muda quando todos os pacotes estão prontos.
        let ready = TempDir::new()?;
        let mut built = Built { notes: plan.left_out().into_iter().collect(), ..Default::default() };
        let count = todo.len() + usize::from(!plan.new.is_empty());
        let step = 1.0 / count.max(1) as f64;
        for (i, (ext, placed)) in todo.into_iter().enumerate() {
            tracker.begin(i as f64 * step, if i + 1 == count { 1.0 } else { (i + 1) as f64 * step });
            let file = format!("{}.{ext}", self.name);
            let from = base.as_ref().map(|b| b.join(&file)).filter(|p| p.is_file());
            let change = ChangeOptions { placed, exact: true, ..Default::default() };
            let summary = build_package(&ready.path().join(&file), self.game, from.as_deref(), change, tracker, cancel).map_err(|e| match e {
                RustyRarError::Other(m) => RustyRarError::Other(format!("{file}: {m}")),
                e => e,
            })?;
            for n in &summary.notes {
                // O projeto já põe as imagens nos dois lugares.
                if !built.notes.contains(n) && !cod_fmt::about_images(n) {
                    built.notes.push(n.clone());
                }
            }
            built.packages.push((output.join(&file), summary));
        }
        if !plan.new.is_empty() {
            tracker.begin((count - 1) as f64 * step, 1.0);
            self.add_sounds(&plan, base.as_deref(), ready.path(), &output, &mut built, tracker, cancel)?;
        }
        cancel.check()?;
        for (to, _) in &built.packages {
            tracker.set_current_file(to.display().to_string());
            place(&ready.path().join(to.file_name().unwrap_or_default()), to)?;
            pending::set(to, None);
        }
        for to in &built.companions {
            place(&ready.path().join(to.file_name().unwrap_or_default()), to)?;
        }
        if let Some(b) = &base {
            built.copied = self.complete(b, &output, &built, cancel)?;
        }
        tracker.finish();
        built.elapsed_ms = started.elapsed().as_millis() as u64;
        Ok(built)
    }

    /// Põe os sons novos no .ff que está pronto em `ready`, ou num que só tem eles.
    #[allow(clippy::too_many_arguments)]
    fn add_sounds(&self, plan: &Plan, base: Option<&Path>, ready: &Path, output: &Path, built: &mut Built, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), RustyRarError> {
        tracker.set_current_file(tr("Lendo os sons novos", "Reading the new sounds"));
        let file = format!("{}.ff", self.name);
        let ff = ready.join(&file);
        let alone = !ff.exists();
        if alone {
            match base.map(|b| b.join(&file)).filter(|p| p.is_file()) {
                Some(b) => copy(&b, &ff)?,
                None => create_blank(&ff, self.game)?,
            }
        }
        // O mod de base pode já ter sons criados aqui: o arquivo deles é refeito com os novos.
        let packs: Vec<PathBuf> = fs::read_dir(ready)?.flatten().map(|e| e.path()).collect();
        for e in base.and_then(|b| fs::read_dir(b).ok()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.contains("_codrar.") && matches!(extension(&name).as_str(), "sabs" | "sabl" | "iwd") {
                copy(&e.path(), &ready.join(e.file_name()))?;
            }
        }
        let sounds: Vec<NewSound> = self.new_sounds(plan)?.into_iter().map(|x| x.1).collect();
        let options = ChangeOptions { archive: ff.clone(), sounds, game: Some(self.game), ..Default::default() };
        let summary = change_package(&options, tracker, cancel)?;
        cod_fmt::close();
        for n in &summary.notes {
            if !built.notes.contains(n) {
                built.notes.push(n.clone());
            }
        }
        match built.packages.iter_mut().find(|p| p.0 == output.join(&file)) {
            Some((_, s)) => {
                s.added += summary.added;
                s.replaced += summary.replaced;
            }
            None => built.packages.push((output.join(&file), summary)),
        }
        built.companions = fs::read_dir(ready)?.flatten().map(|e| e.path()).filter(|p| !packs.contains(p)).map(|p| output.join(p.file_name().unwrap_or_default())).collect();
        built.companions.sort();
        Ok(())
    }

    /// Copia para o destino os outros arquivos do mod de base, sem repetir os que já estão lá.
    fn complete(&self, base: &Path, output: &Path, built: &Built, cancel: &CancelToken) -> Result<u64, RustyRarError> {
        let mut n = 0;
        for e in WalkDir::new(base).into_iter().filter_entry(|e| e.path() != output) {
            cancel.check()?;
            let e = e.map_err(std::io::Error::from)?;
            let Ok(rel) = e.path().strip_prefix(base) else { continue };
            let to = output.join(rel);
            if !e.file_type().is_file() || built.packages.iter().any(|p| p.0 == to) || built.companions.contains(&to) {
                continue;
            }
            let print = |p: &Path| fs::metadata(p).and_then(|m| Ok((m.len(), m.modified()?))).ok();
            if print(e.path()) != print(&to) {
                fs::create_dir_all(to.parent().unwrap_or(output))?;
                fs::copy(e.path(), &to)?;
                n += 1;
            }
        }
        Ok(n)
    }
}

/// O nome de uma imagem sem a pasta das imagens, que não existe num .ipak.
fn bare(rel: &str) -> &str {
    rel.split_once('/').filter(|x| matches!(x.0.to_lowercase().as_str(), "images" | "image")).map_or(rel, |x| x.1)
}

/// Quantos arquivos o projeto tem de cada extensão, para mostrar antes de montar.
pub fn kinds(plan: &Plan) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (_, p) in plan.zone.iter().chain(&plan.sounds).chain(&plan.new) {
        *out.entry(extension(p)).or_default() += 1;
    }
    out
}
