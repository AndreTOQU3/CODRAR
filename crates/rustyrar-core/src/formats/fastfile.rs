//! FastFile (.ff) de WaW, BO1 e BO2. A lista e os tipos sem conversor saem do leitor próprio
//! (`codrar_formats::zone`), em texto. Modelos, materiais, texturas e armas saem pelo Unlinker do
//! OpenAssetTools, embutido no programa.
mod cast;
mod dress;
pub use dress::Carried;
mod health;
mod insert;

pub(in crate::formats) use cast::houses;
pub use insert::stays;
pub(crate) use insert::read_model;
pub(in crate::formats) use insert::{zone_fits, zone_path};

use codrar_formats::lang::tr;
use codrar_formats::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use rayon::prelude::*;
use codrar_formats::{audio::SndAsset, fastfile as ff, ipak, mesh::Model, zone::Zone};
use walkdir::WalkDir;

use crate::formats::cod_fmt::clean_name;
use crate::formats::zip_fmt;
use crate::progress::{CancelToken, ProgressTracker};
use crate::security::{sanitize_extract_path, sanitize_extract_paths};
use crate::tools::{self, TempDir};
use crate::scene::{Scene, picture};
use crate::RustyRarError;

const TOOLS: [(&str, &[u8]); 3] = [
    ("Unlinker.exe.zst", include_bytes!("../../assets/oat/Unlinker.exe.zst")),
    ("msvcp140.dll", include_bytes!("../../assets/oat/msvcp140.dll")),
    ("vcruntime140.dll", include_bytes!("../../assets/oat/vcruntime140.dll")),
];

/// Tipos sem conversor no Unlinker: o texto deles é gerado aqui, a partir da zona.
fn own_kind(game: ff::Game, kind: &str) -> bool {
    matches!(
        kind,
        "fx" | "clipmap" | "clipmap_unused" | "comworld" | "gameworldsp" | "gameworldmp" | "gfxworld" | "destructibledef" | "packindex" | "snddriverglobals" | "ddl"
    ) || match game {
        ff::Game::WorldAtWar => matches!(kind, "impactfx" | "fximpacttable" | "sound" | "techniqueset" | "lightdef"),
        ff::Game::BlackOps => matches!(kind, "menu" | "menulist" | "soundbank" | "soundpatch" | "fximpacttable" | "glasses" | "emblemset" | "xglobals"),
        ff::Game::BlackOps2 => matches!(
            kind,
            "menu" | "menulist" | "fximpacttable" | "soundpatch" | "fonticon" | "glasses" | "emblemset" | "keyvaluepairs" | "xglobals" | "memoryblock" | "skinnedverts" | "footsteptable" | "footstepfxtable"
        ),
    }
}

/// Zonas acima disso só ficam na memória depois de usadas se sobrar bastante nela.
const KEEP_ZONE: usize = 256 << 20;

/// A memória livre do computador, em bytes.
#[cfg(windows)]
fn free_memory() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut [u64; 8]) -> i32;
    }
    // O tamanho da estrutura e a porcentagem em uso dividem o primeiro número. O terceiro é a memória livre.
    let mut s = [0u64; 8];
    s[0] = 64;
    if unsafe { GlobalMemoryStatusEx(&mut s) } != 0 { s[2] as usize } else { 0 }
}

#[cfg(not(windows))]
fn free_memory() -> usize {
    0
}

pub struct Item {
    pub kind: String,
    pub name: String,
    pub display: String,
    pub size: Option<u64>,
    reference: bool,
    /// O texto deste item é gerado aqui, sem o Unlinker.
    own: bool,
    sound: Option<(SndAsset, Vec<u8>)>,
}

impl Item {
    pub fn method(&self) -> &'static str {
        if self.reference {
            "Referência"
        } else if self.sound.is_some() {
            "Som embutido"
        } else {
            "Recurso"
        }
    }
}

/// Imagens que ficam fora do FF: nos IWD, nos IPAK do BO2 e soltas na pasta `images` de um mod.
#[derive(Default)]
struct Companions {
    loose: HashMap<String, PathBuf>,
    iwd: HashMap<String, (PathBuf, String)>,
    ipak: HashMap<u32, Vec<(PathBuf, ipak::Entry)>>,
}

pub struct FastFile {
    path: PathBuf,
    game: ff::Game,
    tmp: TempDir,
    pub items: Vec<Item>,
    /// Tipos já extraídos para a pasta temporária; "*" indica todos.
    dumped: Mutex<HashSet<String>>,
    companions: OnceLock<Companions>,
    /// Cópia com o nome de criação do FF, que as ferramentas exigem.
    renamed: Mutex<Option<PathBuf>>,
    /// Cópia sem a assinatura, se ela não confere.
    unsigned: Mutex<Option<PathBuf>>,
    /// Zona lida. Fica vazia se ela for grande demais, e então é lida de novo quando fizer falta.
    zone: Mutex<Option<Arc<Zone>>>,
}

fn items(zone: &Zone) -> Vec<Item> {
    let item = |(i, a): (usize, &codrar_formats::zone::Asset)| {
        let own = !a.reference && own_kind(zone.game, a.kind);
        Item {
            kind: a.kind.to_owned(),
            name: a.name.clone(),
            display: if own { own_path(a.kind, &a.name, zone.extension(i)) } else { display_path(a.kind, &a.name) },
            size: None,
            reference: a.reference,
            own,
            sound: None,
        }
    };
    zone.assets.iter().enumerate().map(item).collect()
}

/// O caminho de um áudio embutido de um .ff do BO1.
fn loose_sound(name: &str) -> String {
    format!("sound/{}", clean_name(name.strip_prefix("sound/").unwrap_or(name)))
}

/// Os caminhos dos itens de um .ff e se cada um é só uma referência, sem deixar o pacote aberto.
pub fn paths(path: &Path, cancel: &CancelToken) -> Result<Vec<(String, bool)>, RustyRarError> {
    let game = ff::detect(path)?;
    let going = |_: u64, _: u64| !cancel.is_cancelled();
    let data = ff::inflate(path, &going)?;
    let Ok(zone) = Zone::parse(game, &data, &going) else {
        cancel.check()?;
        drop(data);
        return Ok(FastFile::open(path)?.items.into_iter().map(|i| (i.display, i.reference)).collect());
    };
    let mut out: Vec<(String, bool)> = items(&zone).into_iter().map(|i| (i.display, i.reference)).collect();
    if game == ff::Game::BlackOps {
        out.extend(ff::sounds(&data).into_iter().map(|s| (loose_sound(&s.name), false)));
    }
    Ok(out)
}

/// De onde sai cada arquivo de uma extração.
enum Source {
    Dump(PathBuf),
    Sound(usize),
    Own(usize),
    Ready(Vec<u8>),
}

fn other<T>(m: impl Into<String>) -> Result<T, RustyRarError> {
    Err(RustyRarError::Other(m.into()))
}

impl FastFile {
    pub fn open(path: &Path) -> Result<Self, RustyRarError> {
        let path = std::path::absolute(path)?;
        let game = ff::detect(&path)?;
        let tmp = TempDir::new()?;
        tools::unpack(tmp.path(), &TOOLS)?;
        let mut this = Self {
            path,
            game,
            tmp,
            items: Vec::new(),
            dumped: Mutex::default(),
            companions: OnceLock::new(),
            renamed: Mutex::new(None),
            unsigned: Mutex::new(None),
            zone: Mutex::default(),
        };
        let data = ff::inflate(&this.path, &|_, _| true);
        match data.as_ref().map_err(|e| e.to_string()).and_then(|d| Zone::parse(game, d, &|_, _| true).map_err(|e| e.to_string())) {
            Ok(zone) => {
                this.items = items(&zone);
                this.keep(Arc::new(zone));
            }
            // Um FF de um mod pode ter algo que só o outro leitor aceita.
            Err(e) => this.list_with_unlinker().map_err(|_| RustyRarError::Other(t!("O FastFile não pôde ser lido. {e}", "The FastFile could not be read. {e}")))?,
        }
        if let (ff::Game::BlackOps, Ok(zone)) = (game, &data) {
            for s in ff::sounds(zone) {
                let data = zone[s.offset..s.offset + s.info.size as usize].to_vec();
                this.items.push(Item {
                    kind: "som".into(),
                    display: loose_sound(&s.name),
                    name: s.name,
                    size: Some(data.len() as u64),
                    reference: false,
                    own: false,
                    sound: Some((s.info, data)),
                });
            }
        }
        Ok(this)
    }

    fn list_with_unlinker(&mut self) -> Result<(), RustyRarError> {
        let log = self.run(&["--list", "--skip-obj"], None, &CancelToken::new(), &|_| {})?;
        let mut lines = log.lines().skip_while(|l| *l != "Content:");
        if lines.next().is_none() {
            return other(last_error(&log));
        }
        for (kind, name) in lines.filter_map(|l| l.split_once(", ")) {
            if kind.is_empty() || !kind.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') {
                continue;
            }
            let (reference, name) = (name.starts_with(','), name.trim_start_matches(','));
            self.items.push(Item {
                kind: kind.to_owned(),
                name: name.to_owned(),
                display: display_path(kind, name),
                size: None,
                reference,
                own: false,
                sound: None,
            });
        }
        Ok(())
    }

    fn keep(&self, zone: Arc<Zone>) {
        *self.zone.lock().unwrap_or_else(|e| e.into_inner()) = (zone.size() <= KEEP_ZONE || zone.size() < free_memory() / 3).then_some(zone);
    }

    /// A zona, da memória ou lida de novo. Os itens dela têm os mesmos índices de `items`.
    fn zone(&self) -> Result<Arc<Zone>, RustyRarError> {
        if let Some(z) = &*self.zone.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(z.clone());
        }
        let zone = Arc::new(Zone::open(&self.path, &|_, _| true)?);
        self.keep(zone.clone());
        Ok(zone)
    }

    /// Conteúdo de um item gerado a partir da zona, com a extensão certa.
    fn own_file(&self, zone: &Zone, i: usize) -> Result<(&'static str, Vec<u8>), RustyRarError> {
        let item = &self.items[i];
        if zone.assets.get(i).is_none_or(|a| a.name != item.name) {
            return other(tr("O leitor não gerou um arquivo para este item.", "The reader did not produce a file for this item."));
        }
        if item.kind == "image" {
            if let Some(dds) = zone.dds(i) {
                return Ok(("dds", dds));
            }
            let note = tr("Os pixels desta imagem não estão no FastFile nem nos IWD ou IPAK encontrados junto do jogo. Aqui estão os dados dela.", "The pixels of this image are not in the FastFile, nor in the IWD or IPAK files found with the game. These are its details.");
            let json = zone.json(i).replacen('{', &format!("{{\n  \"{}\": \"{note}\",", tr("aviso", "note")), 1);
            return Ok(("json", json.into_bytes()));
        }
        let (extension, text) = zone.text(i);
        Ok((extension, text.into_bytes()))
    }

    pub fn game_name(&self) -> &'static str {
        match self.game {
            ff::Game::WorldAtWar => "World at War",
            ff::Game::BlackOps => "Black Ops",
            ff::Game::BlackOps2 => "Black Ops II",
        }
    }

    /// O arquivo com o nome que o FF tinha ao ser criado. O BO2 confere esse nome, e as ferramentas também.
    fn named(&self) -> Result<PathBuf, RustyRarError> {
        if let Some(p) = &*self.unsigned.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(p.clone());
        }
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let Some(name) = ff::zone_name(&self.path).filter(|n| n != stem && !(n.len() > 30 && stem.starts_with(n.as_str()))) else { return Ok(self.path.clone()) };
        if name.contains(['/', '\\', ':']) {
            return other(tr("Cabeçalho de FastFile inválido.", "Invalid FastFile header."));
        }
        let mut done = self.renamed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = &*done {
            return Ok(p.clone());
        }
        let dir = self.tmp.path().join("nome");
        fs::create_dir_all(&dir)?;
        let copy = dir.join(format!("{name}.ff"));
        fs::hard_link(&self.path, &copy).or_else(|_| fs::copy(&self.path, &copy).map(|_| ()))?;
        Ok(done.insert(copy).clone())
    }

    fn out(&self) -> PathBuf {
        self.tmp.path().join("out")
    }

    /// Quando o OpenAssetTools recusa a assinatura do FF, prepara uma cópia sem ela, que `named` passa a devolver.
    fn unsign(&self, log: &str) -> Result<bool, RustyRarError> {
        if !log.contains("invalid signature") || self.unsigned.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Ok(false);
        }
        let named = self.named()?;
        let dir = self.tmp.path().join("sem_assinatura");
        fs::create_dir_all(&dir)?;
        let copy = dir.join(named.file_name().unwrap_or_default());
        ff::unsigned(&self.path, &copy)?;
        *self.unsigned.lock().unwrap_or_else(|e| e.into_inner()) = Some(copy);
        Ok(true)
    }

    fn run(&self, args: &[&str], out: Option<&Path>, cancel: &CancelToken, line: &dyn Fn(&str)) -> Result<String, RustyRarError> {
        let mut cmd = Command::new(self.tmp.path().join("Unlinker.exe"));
        cmd.arg("--no-color").args(args);
        if let Some(dir) = out {
            cmd.arg("-o").arg(dir);
        }
        let (status, text) = tools::watch(cmd.arg(self.named()?), self.tmp.path(), None, cancel, line).map_err(|e| match e {
            RustyRarError::Io(e) => RustyRarError::Other(t!("O leitor de FastFile não iniciou: {e}", "The FastFile reader did not start: {e}")),
            e => e,
        })?;
        if !status.success() {
            if self.unsign(&text)? {
                return self.run(args, out, cancel, line);
            }
            return other(t!("O leitor de FastFile falhou ({status}). {}", "The FastFile reader failed ({status}). {}", last_error(&text)));
        }
        Ok(text)
    }

    /// Extrai os tipos pedidos, ou tudo com "*", para a pasta temporária.
    fn dump(&self, kinds: &[&str], tracker: Option<&ProgressTracker>, cancel: &CancelToken) -> Result<(), RustyRarError> {
        let mut done = self.dumped.lock().unwrap_or_else(|e| e.into_inner());
        let missing: Vec<&str> = if done.contains("*") { vec![] } else { kinds.iter().copied().filter(|k| !done.contains(*k)).collect() };
        if missing.is_empty() {
            return Ok(());
        }
        let all = missing.contains(&"*");
        // O Unlinker avisa cada recurso pronto: é o que faz a barra andar. Os shaders contam à parte,
        // porque são poucos conjuntos e quase todo o tempo.
        let wanted = |i: &&Item| !i.reference && !i.own && i.sound.is_none() && (all || missing.contains(&i.kind.as_str()));
        let (shaders, others): (Vec<&Item>, Vec<&Item>) = self.items.iter().filter(wanted).partition(|i| i.kind == "techniqueset");
        let ready = [AtomicU64::new(0), AtomicU64::new(0)];
        let line = |l: &str| {
            if let (Some(t), Some(name)) = (tracker, l.strip_prefix("Dumped ")) {
                ready[usize::from(name.starts_with("techniqueset"))].fetch_add(1, Relaxed);
                t.set_current_file(name.split('"').nth(1).unwrap_or(name));
                let part = |n: usize, of: usize, weight: u64| if of == 0 { (0, 0) } else { (ready[n].load(Relaxed).min(of as u64) * weight * 1000 / of as u64, weight * 1000) };
                let (a, b) = (part(0, others.len(), 1), part(1, shaders.len(), 3));
                t.fraction(a.0 + b.0, a.1 + b.1);
            }
        };
        let part = |flag: &str, kinds: &str| self.run(&["-v", "--image-format", "IWI", flag, kinds], Some(&self.out()), cancel, &line);
        if all {
            // Os shaders são a maior parte dos arquivos: um segundo processo cuida só deles.
            std::thread::scope(|s| {
                let shaders = (self.game != ff::Game::WorldAtWar).then(|| s.spawn(|| part("--include-assets", "techniqueset")));
                let rest = part("--exclude-assets", "techniqueset");
                shaders.map_or(Ok(String::new()), |h| h.join().unwrap_or_else(|_| other("Unlinker"))).and(rest)
            })?;
        } else {
            part("--include-assets", &missing.join(","))?;
        }
        done.extend(missing.into_iter().map(str::to_owned));
        Ok(())
    }

    /// Arquivo que o Unlinker gerou para um item, a partir da pasta temporária.
    fn find(&self, item: &Item, exists: &dyn Fn(&str) -> bool) -> Option<String> {
        let n = clean_name(&item.name);
        let k = item.kind.as_str();
        let mut tries = match k {
            "image" => vec![format!("images/{n}.iwi")],
            "material" => {
                let base = item.name.split('(').next().unwrap_or_default().replace('*', "_");
                vec![format!("materials/{n}.json"), format!("materials/generated/{base}.json")]
            }
            "techniqueset" => vec![format!("techsets/{n}.techset")],
            "loadedsound" => {
                let stem = n.rsplit_once('.').map_or(n.as_str(), |x| x.0);
                vec![format!("sound/{n}"), format!("sound/{stem}.wav"), format!("sound/{stem}.xwma")]
            }
            "physpreset" => vec![format!("physic/{n}")],
            "weapon" => vec![format!("weapons/{n}")],
            "vehicle" => vec![format!("vehicles/{n}")],
            "lightdef" => vec![format!("lights/{n}")],
            "mapents" => vec![format!("{n}.ents")],
            "menu" => vec![format!("ui/{n}.menu"), format!("ui_mp/{n}.menu")],
            "soundbank" => vec![format!("soundbank/{n}.aliases.csv")],
            _ => vec![],
        };
        tries.extend([n.clone(), format!("{k}/{n}"), format!("{k}/{n}.json")]);
        tries.into_iter().find(|t| exists(t))
    }

    fn unavailable(&self, item: &Item) -> Result<(), RustyRarError> {
        if item.reference {
            return other(tr("Este item é só uma referência. O conteúdo está em outro FastFile.", "This item is only a reference. Its content is in another FastFile."));
        }
        Ok(())
    }

    pub fn read(&self, i: usize, cancel: &CancelToken) -> Result<Vec<u8>, RustyRarError> {
        let item = &self.items[i];
        if let Some((info, data)) = &item.sound {
            return Ok(info.decode(data)?.into_pcm()?.to_wav());
        }
        if item.kind == "image" {
            if let Some(data) = self.external_image(&item.name)? {
                return Ok(data);
            }
        }
        self.unavailable(item)?;
        if !item.own {
            self.dump(&[&item.kind], None, cancel)?;
            if item.kind == "localize" {
                return self.localized(&item.name);
            }
            if let Some(rel) = self.find(item, &|r| self.out().join(r).is_file()) {
                return Ok(fs::read(self.out().join(rel))?);
            }
        }
        Ok(self.own_file(&*self.zone()?, i)?.1)
    }

    /// Lê vários itens, com uma só passagem do Unlinker. Os que não têm conteúdo ficam de fora.
    pub fn read_many(&self, picked: &[usize], tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Vec<(usize, Vec<u8>)>, RustyRarError> {
        let there = |i: &&usize| !self.items[**i].reference && self.items[**i].sound.is_none();
        let kinds: HashSet<&str> = picked.iter().filter(there).map(|&i| &self.items[i]).filter(|i| !i.own).map(|i| i.kind.as_str()).collect();
        self.dump(&kinds.iter().copied().collect::<Vec<_>>(), Some(tracker), cancel)?;
        let texts = if kinds.contains("localize") { self.all_localized()? } else { HashMap::new() };
        let one = |&i: &usize| -> Option<(usize, Vec<u8>)> {
            let item = &self.items[i];
            if item.kind == "localize" {
                return texts.get(&item.name).map(|t| (i, t.clone().into_bytes()));
            }
            self.read(i, cancel).ok().map(|d| (i, d))
        };
        let out = picked.par_iter().filter(there).filter_map(one).collect();
        cancel.check()?;
        Ok(out)
    }

    /// Todos os textos de tradução, pelo código completo de cada um.
    fn all_localized(&self) -> Result<HashMap<String, String>, RustyRarError> {
        let codes: HashSet<&str> = self.items.iter().filter(|i| i.kind == "localize").map(|i| i.name.as_str()).collect();
        let mut out: HashMap<String, String> = HashMap::new();
        for f in WalkDir::new(self.out()).into_iter().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "str")) {
            let prefix = f.path().file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_uppercase();
            let mut at = None;
            for line in game_text(&fs::read(f.path())?).lines() {
                if let Some(r) = line.strip_prefix("REFERENCE") {
                    let whole = format!("{prefix}_{}", r.trim());
                    at = Some(if codes.contains(whole.as_str()) { whole } else { r.trim().to_owned() });
                }
                if let Some(t) = at.as_ref().filter(|_| line != "ENDMARKER").map(|a| out.entry(a.clone()).or_default()) {
                    if !t.is_empty() {
                        t.push('\n');
                    }
                    t.push_str(line);
                }
            }
        }
        out.values_mut().for_each(|t| t.truncate(t.trim_end().len()));
        Ok(out)
    }

    /// Texto de uma entrada dentro dos .str gerados.
    fn localized(&self, name: &str) -> Result<Vec<u8>, RustyRarError> {
        for f in WalkDir::new(self.out()).into_iter().flatten() {
            let p = f.path();
            if p.extension().is_none_or(|e| e != "str") {
                continue;
            }
            // FILE + REFERENCE formam o nome completo.
            let prefix = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_uppercase();
            let short = name.strip_prefix(&prefix).map_or(name, |s| s.trim_start_matches('_'));
            let mut found = false;
            let mut text = String::new();
            for line in game_text(&fs::read(p)?).lines() {
                if let Some(r) = line.strip_prefix("REFERENCE") {
                    if found {
                        break;
                    }
                    found = r.trim() == short || r.trim() == name;
                }
                if found {
                    text.push_str(line);
                    text.push('\n');
                }
            }
            if found {
                return Ok(text.trim_end().as_bytes().to_vec());
            }
        }
        other(tr("Texto não encontrado no arquivo de tradução.", "Text not found in the localization file."))
    }

    fn external_image(&self, name: &str) -> Result<Option<Vec<u8>>, RustyRarError> {
        let c = self.companions.get_or_init(|| self.scan_companions());
        // O que o mod traz vale no lugar do que é do jogo.
        let key = format!("images/{}.iwi", name.to_lowercase());
        if let Some(p) = c.loose.get(&key) {
            return Ok(Some(fs::read(p)?));
        }
        if let Some((p, entry)) = c.iwd.get(&key) {
            return Ok(Some(zip_fmt::read_zip(p, entry, None, usize::MAX - 1)?.0));
        }
        if self.game == ff::Game::BlackOps2 {
            let Some(hits) = c.ipak.get(&ipak::name_hash(name)) else { return Ok(None) };
            let stem = |p: &Path| p.file_stem().map(|s| s.to_ascii_lowercase());
            let same = hits.iter().all(|h| h.1.data_hash == hits[0].1.data_hash);
            // Com versões diferentes, só o IPAK de mesmo nome é certo. Senão, o Unlinker decide.
            let hit = if same { hits.first() } else { hits.iter().find(|h| stem(&h.0) == stem(&self.path)) };
            return hit.map(|(p, e)| Ok(ipak::read(p, e)?)).transpose();
        }
        Ok(None)
    }

    pub fn scene(&self, i: usize) -> Result<Scene, RustyRarError> {
        self.unavailable(&self.items[i])?;
        let zone = self.zone()?;
        let model = match self.items[i].kind.as_str() {
            "xmodel" => Model::from_zone(&zone, i)?,
            "material" => Model::sample(&zone, i)?,
            _ => return crate::scene::not_a_model(),
        };
        Ok(self.dressed(&zone, model))
    }

    fn scan_companions(&self) -> Companions {
        let mut dirs = Vec::new();
        // Uma versão com mudanças por aplicar fica longe dos outros arquivos do jogo.
        let place = crate::pending::original(&self.path);
        let here = place.parent().unwrap_or(Path::new("."));
        dirs.push(here.to_path_buf());
        // Um mod do Plutonium também usa as imagens soltas que valem para todos os mods: `t6/images`, ao lado de `t6/mods`.
        let shared = here.ancestors().find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mods") || n.eq_ignore_ascii_case("usermaps"))).and_then(Path::parent);
        // <jogo>/zone/<idioma>/arquivo.ff
        // As imagens de um mapa do Plutonium ficam na pasta dele, e um mod pode trazer só o .ff do mapa.
        if let (Some(all), Some(stem)) = (shared, place.file_stem()) {
            dirs.push(all.join("usermaps").join(stem));
        }
        if let Some(root) = crate::games::of(&place).or_else(|| crate::games::root(self.game)) {
            dirs.extend([root.join("zone").join("all"), root.join("main")]);
        }
        let mut c = Companions::default();
        for dir in shared.into_iter().chain([here]).map(|d| d.join("images")) {
            for f in fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().to_lowercase();
                if name.ends_with(".iwi") {
                    c.loose.insert(format!("images/{name}"), f.path());
                }
            }
        }
        // O que uma mudança ainda não aplicada traz vale mais do que tudo o que já está no lugar.
        let fresh = crate::pending::companions(&self.path);
        dirs.push(fresh.clone());
        let mut seen = HashSet::new();
        for dir in dirs {
            if !seen.insert(dir.to_string_lossy().to_lowercase()) {
                continue;
            }
            let mut files: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).collect();
            files.sort();
            for p in files {
                let ext = p.extension().map(|e| e.to_ascii_lowercase()).unwrap_or_default();
                if self.game == ff::Game::BlackOps2 && ext == "ipak" {
                    for e in ipak::list(&p).unwrap_or_default() {
                        c.ipak.entry(e.name_hash).or_default().push((p.clone(), e));
                    }
                } else if ext == "iwd" {
                    for name in zip_fmt::names(&p).unwrap_or_default() {
                        let key = name.to_lowercase();
                        if key.ends_with(".iwi") {
                            // No jogo, o último em ordem alfabética vale; o do mod vale mais do que os do jogo.
                            if dir == here || dir == fresh || c.iwd.get(&key).is_none_or(|k| k.0.parent() != Some(here)) {
                                c.iwd.insert(key, (p.clone(), name));
                            }
                        }
                    }
                }
            }
        }
        // Por último, o que há na pasta que a pessoa carregou.
        let Some(folder) = crate::library::loaded() else { return c };
        for (k, p) in folder.packages.iter().enumerate() {
            if p.is_loose() {
                for (name, _) in p.items().filter(|i| i.0.to_lowercase().ends_with(".iwi")) {
                    let file = name.rsplit('/').next().unwrap_or(name).to_lowercase();
                    c.loose.entry(format!("images/{file}")).or_insert_with(|| folder.root.join(name));
                }
                continue;
            }
            let path = folder.place(k);
            if path.parent().is_some_and(|d| seen.contains(&d.to_string_lossy().to_lowercase())) {
                continue;
            }
            match p.path.extension().map(|e| e.to_ascii_lowercase()).unwrap_or_default().to_str() {
                Some("ipak") if self.game == ff::Game::BlackOps2 => ipak::list(&path).unwrap_or_default().into_iter().for_each(|e| c.ipak.entry(e.name_hash).or_default().push((path.clone(), e))),
                Some("iwd" | "zip" | "pk3") => {
                    for (name, _) in p.items().filter(|i| i.0.to_lowercase().ends_with(".iwi")) {
                        c.iwd.entry(name.to_lowercase()).or_insert_with(|| (path.clone(), name.to_owned()));
                    }
                }
                _ => {}
            }
        }
        c
    }

    /// Sem seleção, copia tudo o que o Unlinker gera, inclusive modelos e shaders, e completa com o
    /// que ele não converte.
    pub fn extract(
        &self,
        picked: &[usize],
        all: bool,
        dest: &Path,
        overwrite: bool,
        tracker: &ProgressTracker,
        cancel: &CancelToken,
    ) -> Result<(), RustyRarError> {
        tracker.set_current_file(tr("Lendo o FastFile", "Reading the FastFile"));
        let kinds: Vec<&str> = if all {
            vec!["*"]
        } else {
            let used: HashSet<&str> = picked.iter().map(|&i| &self.items[i]).filter(|i| !i.reference && !i.own && i.sound.is_none()).map(|i| i.kind.as_str()).collect();
            used.into_iter().collect()
        };
        // A conversão do Unlinker é quase todo o tempo; gravar no destino é o resto, que cresce
        // quando ele fica em outro disco.
        let near = std::path::absolute(dest).is_ok_and(|d| d.components().next() == self.tmp.path().components().next());
        let split = if kinds.is_empty() { 0.0 } else if near { 0.85 } else { 0.65 };
        tracker.stage(0.0, split);
        self.dump(&kinds, Some(tracker), cancel)?;
        tracker.stage(split, 1.0);
        tracker.fraction(0, 1);

        let out = self.out();
        let made: Vec<String> = WalkDir::new(&out)
            .into_iter()
            .flatten()
            .filter(|f| f.file_type().is_file())
            .filter_map(|f| Some(f.path().strip_prefix(&out).ok()?.to_string_lossy().replace('\\', "/")))
            .collect();
        let known: HashMap<String, &String> = made.iter().map(|r| (r.to_lowercase(), r)).collect();
        // Destino de cada arquivo, sem repetir.
        let mut jobs: BTreeMap<String, Source> = BTreeMap::new();
        if all {
            jobs.extend(made.iter().map(|r| (r.clone(), Source::Dump(out.join(r)))));
        }
        let mut last_problem = None;
        let mut zone = None;
        let texts: HashSet<&str> = picked.iter().map(|&i| &self.items[i]).filter(|i| i.kind == "localize").map(|i| i.name.as_str()).collect();
        let whole_text = self.items.iter().all(|i| i.kind != "localize" || texts.contains(i.name.as_str()));
        for &i in picked {
            cancel.check()?;
            let item = &self.items[i];
            if item.sound.is_some() {
                jobs.insert(item.display.clone(), Source::Sound(i));
                continue;
            }
            if let Err(e) = self.unavailable(item) {
                last_problem = Some(e);
                continue;
            }
            if item.own {
                jobs.insert(item.display.clone(), Source::Own(i));
                continue;
            }
            if item.kind == "localize" {
                for r in made.iter().filter(|r| !all && r.ends_with(".str")) {
                    let p = out.join(r);
                    // O Unlinker grava todos os textos num arquivo. Só os escolhidos saem.
                    if !jobs.contains_key(r) {
                        jobs.insert(r.clone(), if whole_text { Source::Dump(p) } else { Source::Ready(insert::only(&fs::read(p)?, &texts)) });
                    }
                }
                continue;
            }
            if let Some(rel) = self.find(item, &|r| known.contains_key(&r.to_lowercase())) {
                if all {
                    continue;
                }
                let rel = known[&rel.to_lowercase()].clone();
                let p = out.join(&rel);
                if item.kind == "xmodel" {
                    // O JSON do modelo aponta para as malhas de cada LOD.
                    let json = fs::read_to_string(&p).unwrap_or_default();
                    for part in json.split('"').filter(|s| s.starts_with("model_export/")) {
                        if out.join(part).is_file() {
                            jobs.insert(part.to_owned(), Source::Dump(out.join(part)));
                        }
                    }
                }
                jobs.insert(rel, Source::Dump(p));
                continue;
            }
            // O Unlinker não converteu este item: vale o que der para tirar do jogo ou da zona.
            let name = clean_name(&item.name);
            if item.kind == "image" {
                if let Some(data) = self.external_image(&item.name)? {
                    jobs.insert(format!("images/{name}.iwi"), Source::Ready(data));
                    continue;
                }
            }
            if zone.is_none() {
                zone = Some(self.zone()?);
            }
            match zone.as_deref().map(|z| self.own_file(z, i)) {
                Some(Ok((extension, data))) => {
                    let folder = if item.kind == "image" { "images" } else { &item.kind };
                    jobs.insert(own_path(folder, &item.name, extension), Source::Ready(data));
                }
                Some(Err(e)) => last_problem = Some(e),
                None => {}
            }
        }
        if jobs.is_empty() {
            return Err(last_problem.unwrap_or_else(|| RustyRarError::Other(tr("Nenhum arquivo para extrair.", "No files to extract.").into())));
        }

        let names: Vec<&str> = jobs.keys().map(String::as_str).collect();
        let checked = sanitize_extract_paths(dest, &names, overwrite)?;
        let targets: Vec<_> = jobs.into_iter().zip(checked).map(|((rel, source), target)| (rel, source, target)).collect();
        tracker.set_totals(targets.len() as u64, 0);
        // Pasta que ainda não existe no destino vai inteira, de uma vez.
        let mut whole = HashSet::new();
        if all {
            // Os arquivos saem da pasta temporária; a próxima prévia extrai de novo o que precisar.
            self.dumped.lock().unwrap_or_else(|e| e.into_inner()).clear();
            fs::create_dir_all(dest)?;
            for dir in fs::read_dir(&out)?.flatten().filter(|d| d.path().is_dir()) {
                let name = dir.file_name().to_string_lossy().into_owned();
                let target = sanitize_extract_path(dest, &name)?;
                if !target.exists() && fs::rename(dir.path(), target).is_ok() {
                    whole.insert(name);
                }
            }
        }
        let folders: HashSet<&Path> = targets.iter().filter_map(|t| t.2.parent()).collect();
        for f in folders {
            fs::create_dir_all(f)?;
        }
        // Um mapa inteiro em texto demora bem mais do que mover um arquivo pronto.
        let weight = |s: &Source| match s {
            Source::Dump(_) => 1,
            Source::Own(i) if self.items[*i].kind.contains("world") || self.items[*i].kind.starts_with("clipmap") => 2000,
            _ => 5,
        };
        let total = targets.iter().map(|t| weight(&t.1)).sum();
        let done = AtomicU64::new(0);
        let step = |source: &Source, bytes: u64| {
            tracker.inc_bytes(bytes);
            tracker.inc_files(1);
            tracker.fraction(done.fetch_add(weight(source), Relaxed) + weight(source), total);
        };
        // Mover dentro do mesmo disco é imediato, e um de cada vez: em paralelo o NTFS trava na pasta.
        let mut moved = false;
        let in_whole = |rel: &str| rel.split_once('/').is_some_and(|(top, _)| whole.contains(top));
        if all {
            for (rel, source, target) in &targets {
                let Source::Dump(from) = source else { continue };
                if in_whole(rel) {
                    step(source, target.metadata()?.len());
                    continue;
                }
                cancel.check()?;
                let size = from.metadata()?.len();
                if fs::rename(from, target).is_err() {
                    if !moved {
                        break; // Outro disco: copia tudo em paralelo, logo abaixo.
                    }
                    fs::copy(from, target)?;
                }
                moved = true;
                tracker.set_current_file(rel);
                step(source, size);
            }
        }
        let zone = if targets.iter().any(|t| matches!(t.1, Source::Own(_))) { Some(self.zone()?) } else { None };
        targets.par_iter().try_for_each(|(rel, source, target)| -> Result<(), RustyRarError> {
            if matches!(source, Source::Dump(_)) && (moved || in_whole(rel)) {
                return Ok(());
            }
            cancel.check()?;
            tracker.set_current_file(rel);
            let bytes = match (source, &zone) {
                (Source::Dump(from), _) => fs::copy(from, target)?,
                (Source::Ready(data), _) => write(target, data)?,
                (Source::Own(i), Some(z)) => write(target, &self.own_file(z, *i)?.1)?,
                (Source::Sound(i) | Source::Own(i), _) => write(target, &self.read(*i, cancel)?)?,
            };
            step(source, bytes);
            Ok(())
        })
    }

    /// Lê a zona inteira de novo, até o último recurso, e decodifica os sons.
    pub fn test(&self, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), RustyRarError> {
        tracker.set_current_file(tr("Lendo o FastFile", "Reading the FastFile"));
        tracker.stage(0.0, 0.8);
        let read = Zone::open(&self.path, &|done, total| {
            tracker.fraction(done, total);
            !cancel.is_cancelled()
        });
        cancel.check()?;
        if read.is_err() {
            self.run(&["--list", "--skip-obj"], None, cancel, &|_| {})?;
        }
        tracker.set_totals(self.items.len() as u64, 0);
        tracker.stage(0.8, 1.0);
        let sounds: Vec<_> = self.items.iter().filter_map(|i| i.sound.as_ref()).collect();
        for (n, (info, data)) in sounds.iter().enumerate() {
            cancel.check()?;
            info.decode(data)?;
            tracker.inc_bytes(data.len() as u64);
            tracker.fraction(n as u64 + 1, sounds.len() as u64);
        }
        tracker.inc_files(self.items.len() as u64);
        Ok(())
    }
}

fn write(target: &Path, data: &[u8]) -> Result<u64, RustyRarError> {
    fs::write(target, data)?;
    Ok(data.len() as u64)
}

/// Os textos do jogo usam um byte por letra; os de um mod podem estar em UTF-8.
fn game_text(data: &[u8]) -> String {
    let one = |l: &[u8]| std::str::from_utf8(l).map_or_else(|_| l.iter().map(|&b| char::from(b)).collect(), str::to_owned);
    data.split(|&b| b == b'\n').map(one).collect::<Vec<_>>().join("\n")
}

fn last_error(log: &str) -> String {
    let problem = |l: &&str| !l.starts_with("Dumped ") && (l.to_lowercase().contains("error") || l.to_lowercase().contains("fail"));
    log.lines().rev().find(problem).unwrap_or_default().to_owned()
}

/// Caminho de um item gerado aqui: a pasta é o tipo, e a extensão diz o formato do texto.
fn own_path(kind: &str, name: &str, extension: &str) -> String {
    // Há itens sem nome, como a tabela de impactos do WaW.
    let n = if name.trim().is_empty() { kind.to_owned() } else { clean_name(name) };
    let ready = n.to_lowercase().ends_with(&format!(".{extension}")) || kind == "menulist" && n.ends_with(".txt");
    if ready { format!("{kind}/{n}") } else { format!("{kind}/{n}.{extension}") }
}

fn display_path(kind: &str, name: &str) -> String {
    let n = clean_name(name);
    match kind {
        "image" => format!("image/{n}.iwi"),
        "material" => format!("material/{n}.json"),
        "xmodel" => format!("xmodel/{n}.json"),
        "techniqueset" => format!("techniqueset/{n}.techset"),
        "menu" => format!("menu/{n}.menu"),
        _ => format!("{kind}/{n}"),
    }
}
