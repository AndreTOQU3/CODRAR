//! Insere arquivos num pacote que já existe e apaga itens dele. O pacote novo é montado e conferido à parte, e só então
//! toma o lugar do original, ou fica guardado até a pessoa aplicar: se algo der errado no caminho, o original fica como
//! estava.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use codrar_formats::fastfile::Game;
use codrar_formats::image::Image;
use codrar_formats::mesh::rig::Fit;
use codrar_formats::lang::tr;
use codrar_formats::audio::Pcm;
use codrar_formats::{iwi, sound, t};

use crate::RustyRarError;
use crate::detect::detect_format;
use crate::formats::{InputItem, cod_fmt, collect_input_items, sevenz_fmt, tar_fmt, zip_fmt};
use crate::model::ArchiveFormat;
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};
use crate::security::normalize_archive_entry_path;
use crate::sounds::{NewSound, Tune};

/// O que fazer com os itens do pacote que têm o mesmo nome de um arquivo novo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Existing {
    #[default]
    Replace,
    /// Deixa esses itens como estão e insere só os outros arquivos.
    Skip,
    /// Não muda nada e devolve os nomes em `RustyRarError::Replaces`.
    Ask,
}

#[derive(Debug, Clone, Default)]
pub struct ChangeOptions {
    pub archive: PathBuf,
    /// Arquivos e pastas do disco que entram no pacote.
    pub inputs: Vec<PathBuf>,
    /// Arquivos do disco que entram neste caminho exato do pacote. Pedem `folder` vazia e `exact`.
    pub placed: Vec<(PathBuf, String)>,
    /// Itens e pastas do pacote que saem dele.
    pub remove: Vec<String>,
    /// Itens e pastas do pacote que mudam de nome: o caminho de agora e o novo. Não se junta com outras mudanças.
    pub rename: Vec<(String, String)>,
    /// Áudios que viram sons novos de um .ff. Também não se juntam com outras mudanças.
    pub sounds: Vec<NewSound>,
    /// Mudanças em como os sons de um .ff tocam.
    pub tunes: Vec<Tune>,
    /// Sons do pacote que ficam mais altos ou mais baixos, e quantas vezes. O próprio áudio muda.
    pub louder: Vec<(String, f32)>,
    /// Itens de outro .ff que entram neste, com tudo o que eles usam. Também não se juntam com outras mudanças.
    pub graft: Option<Graft>,
    /// Um .glb que vira um modelo novo de um .ff, com material e textura. Também não se junta com outras mudanças.
    pub model: Option<NewModel>,
    /// Arquivos .ipak, sem a extensão, que o jogo passa a ler com este .ff do BO2.
    pub read: Vec<String>,
    /// Pasta do pacote que recebe os arquivos. Vazia é a raiz.
    pub folder: String,
    /// Os arquivos ficam nessa pasta mesmo que outra tenha um item com o mesmo nome.
    pub exact: bool,
    /// Um script que troca outro que está em texto num .ff continua em texto. Ele ainda precisa compilar sem erro.
    pub keep_text: bool,
    pub existing: Existing,
    /// Num item que muda de pasta, o arquivo que entra e o item de onde ele veio. Se for pulado, o item fica.
    pub moved: Vec<(PathBuf, String)>,
    /// Itens que ficam, mesmo que a pasta deles esteja em `remove`.
    pub stay: Vec<String>,
    pub password: Option<String>,
    /// Guarda o original como `.bak` antes da primeira mudança.
    pub backup: bool,
    /// Arquivo que recebe a versão nova. O original não muda até `apply_package`. Sem ele, a mudança vale na hora.
    pub into: Option<PathBuf>,
    /// Jogo de um .iwd que ainda não tem imagens nem sons que digam qual é.
    pub game: Option<Game>,
}

/// Um modelo feito em outro programa, ou de outro jogo, que entra num .ff com os materiais e as texturas dele.
#[derive(Debug, Clone, PartialEq)]
pub struct NewModel {
    /// Um .glb, ou o .ff que tem o modelo `item`.
    pub glb: PathBuf,
    /// O modelo de outro .ff, como xmodel/nome.json. Ele vem com os ossos dele, e os materiais são convertidos.
    pub item: Option<String>,
    pub name: String,
    /// Quantas unidades do jogo vale cada unidade do arquivo.
    pub scale: f32,
    /// Perto de quantos triângulos ele deve ter, se vier com mais.
    pub faces: usize,
    /// Põe os pés do modelo no ponto em que o jogo o cria, e a frente dele para onde o jogo aponta.
    pub upright: bool,
    /// Põe junto um script que cerca o modelo com caixas invisíveis, para o jogador não passar por dentro. Só no BO2.
    pub solid: bool,
    /// Põe no lugar do modelo que já tem este nome, em vez de recusar.
    pub replace: bool,
    /// A pasta do jogo: dela sai um material comum que serve de modelo, se o .ff não tem um.
    pub game: Option<PathBuf>,
    /// Usa os ossos do modelo que ele troca, para as animações continuarem. É experimental.
    pub bones: Option<Fit>,
}

impl NewModel {
    /// Os níveis que o programa oferece, do mais bonito para o mais leve.
    pub const FACES: [usize; 3] = [60_000, 30_000, 10_000];
    /// Os mesmos níveis para um modelo com ossos.
    pub const LIMBS: [usize; 3] = [30_000, 10_000, 5_000];

    /// O modelo como ele vai entrar, ainda com todos os triângulos e sem os ossos do jogo, com as texturas para mostrá-lo.
    pub fn read(&self) -> Result<crate::scene::Scene, RustyRarError> {
        Ok(cod_fmt::read_model(self, &|_| false)?.scene(&self.glb))
    }

    /// Os nomes dos materiais de um .glb, sem ler o resto do arquivo.
    pub fn materials(glb: &Path) -> Option<Vec<String>> {
        use std::io::Read;
        let mut f = std::fs::File::open(glb).ok()?;
        let mut head = [0; 20];
        f.read_exact(&mut head).ok()?;
        let n = u32::from_le_bytes(head[12..16].try_into().ok()?);
        let mut json = Vec::new();
        f.take(n.into()).read_to_end(&mut json).ok()?;
        let v: serde_json::Value = serde_json::from_slice(&json).ok()?;
        Some(v["materials"].as_array().into_iter().flatten().map(|m| m["name"].as_str().unwrap_or_default().to_owned()).collect())
    }

    /// O nome precisa ser como os do jogo, e o tamanho, um que exista.
    pub fn check(&self) -> Result<(), RustyRarError> {
        let n = &self.name;
        if n.is_empty() || n.len() > 48 || !n.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
            return Err(RustyRarError::Other(tr("O nome do modelo só pode ter letras minúsculas sem acento, números e _, até 48 letras.", "The model name can only have lowercase letters without accents, numbers and _, up to 48 letters.").into()));
        }
        if !(self.scale.is_finite() && self.scale > 0.0) {
            return Err(RustyRarError::Other(tr("O tamanho do modelo precisa ser maior que zero.", "The model size must be greater than zero.").into()));
        }
        Ok(())
    }
}

/// Itens a trazer de outro .ff do mesmo jogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graft {
    pub from: PathBuf,
    pub items: Vec<String>,
}

/// Se itens de um .ff podem passar para outro sem virar arquivos no caminho.
pub fn can_graft(from: &Path, to: &Path, items: &[String]) -> bool {
    let game = |p: &Path| codrar_formats::fastfile::detect(&pending::live(p)).ok();
    let (Some(a), Some(b)) = (game(from), game(to)) else { return false };
    let stays = |i: &String| {
        let kind = i.split('/').next().unwrap_or_default().to_lowercase();
        crate::formats::fastfile::stays(&kind) || kind == "sound" && a != Game::WorldAtWar
    };
    a == b && !items.iter().any(stays)
}

/// Os itens de um pacote de onde vieram os arquivos extraídos. `moved` diz o caminho com que cada arquivo, ou
/// pasta, saiu. Sem resposta se um deles não corresponde a um item só.
pub fn origins(archive: &Path, password: Option<&str>, moved: &[(PathBuf, String)], files: &[PathBuf]) -> Option<Vec<String>> {
    if files.is_empty() {
        return Some(Vec::new());
    }
    let out = |file: &PathBuf| {
        moved.iter().find_map(|(from, item)| {
            let rest = file.strip_prefix(from).ok()?.to_string_lossy().replace('\\', "/");
            Some(if rest.is_empty() { item.clone() } else { format!("{item}/{rest}") })
        })
    };
    let paths: Vec<String> = files.iter().map(out).collect::<Option<_>>()?;
    if detect_format(archive).ok()? == ArchiveFormat::FastFile {
        return cod_fmt::items_of(&pending::live(archive), &paths);
    }
    let listing = crate::list_archive(archive, password).ok()?;
    let known: HashSet<&str> = listing.entries.iter().map(|e| e.path.as_str()).collect();
    paths.iter().all(|p| known.contains(p.as_str())).then_some(paths)
}

/// Onde um arquivo de texto novo entra num pacote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub path: String,
    /// Ele pode entrar vazio. Os outros só entram com o conteúdo.
    pub empty: bool,
    /// Vira mais de um item no pacote, com outros nomes.
    pub many: bool,
}

/// O lugar de um arquivo de texto novo. `name` pode ter pastas, a partir da pasta `folder` do pacote.
pub fn new_item(archive: &Path, folder: &str, name: &str) -> Result<NewItem, RustyRarError> {
    let format = detect_format(archive)?;
    match format {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::home(&pending::live(archive), format, folder, name),
        _ if !format.supports_insert() => Err(RustyRarError::Other(tr("Este formato só pode ser lido.", "This format can only be read.").into())),
        _ => Ok(NewItem { path: if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }, empty: true, many: false }),
    }
}

/// Diz por que um item não pode ser gravado de novo no pacote, se for o caso.
pub fn rewritable(archive: &Path, entry: &str) -> Result<(), RustyRarError> {
    let format = detect_format(archive)?;
    match format {
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::rewritable(&pending::live(archive), format, entry),
        _ if !format.supports_insert() => Err(RustyRarError::Other(tr("Este formato só pode ser lido.", "This format can only be read.").into())),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChangeSummary {
    pub replaced: u64,
    pub added: u64,
    pub removed: u64,
    /// Arquivos que não entraram, ou não por inteiro, porque o item já existia.
    pub skipped: Vec<PathBuf>,
    /// O que a pessoa precisa saber sobre o resultado.
    pub notes: Vec<String>,
    /// Cópia do pacote original.
    pub backup: Option<PathBuf>,
    /// A versão nova, quando ela ficou à parte.
    pub version: Option<PathBuf>,
    /// Como estava o arquivo original, se foi dele que a versão nova saiu.
    pub stamp: Option<Stamp>,
    pub elapsed_ms: u64,
}

/// O que cada formato recebe para montar o pacote novo.
pub(crate) struct Job<'a> {
    pub path: &'a Path,
    pub items: &'a [InputItem],
    pub folder: &'a str,
    pub exact: bool,
    pub keep_text: bool,
    /// Os itens que já existem ficam como estão.
    pub skip: bool,
    pub remove: &'a HashSet<String>,
    pub stay: &'a HashSet<String>,
    pub password: Option<&'a str>,
    pub out: &'a Path,
    pub tracker: &'a ProgressTracker,
    pub cancel: &'a CancelToken,
    pub game: Option<Game>,
}

impl Job<'_> {
    /// Caminho do arquivo dentro do pacote.
    pub fn place(&self, item: &InputItem) -> String {
        if self.folder.is_empty() { item.archive_path.clone() } else { format!("{}/{}", self.folder, item.archive_path) }
    }

    /// O item sai do pacote, sozinho ou com a pasta dele.
    pub fn removes(&self, path: &str) -> bool {
        if self.remove.is_empty() {
            return false;
        }
        let path = path.replace('\\', "/");
        let path = path.trim_start_matches("./").trim_end_matches('/');
        !self.stay.contains(path) && (self.remove.contains(path) || path.match_indices('/').any(|(i, _)| self.remove.contains(&path[..i])))
    }

    pub fn files(&self) -> impl Iterator<Item = &InputItem> {
        self.items.iter().filter(|i| !i.is_dir)
    }

    /// Pastas vazias. As outras existem por causa dos arquivos delas.
    pub fn empty_folders(&self) -> impl Iterator<Item = &InputItem> {
        self.items.iter().filter(|d| d.is_dir && !self.items.iter().any(|i| i.archive_path.starts_with(&format!("{}/", d.archive_path))))
    }
}

/// Os itens do pacote que seriam substituídos.
#[derive(Default)]
pub(crate) struct Found {
    pub names: Vec<String>,
    /// Posições em `Job::items` dos arquivos que só substituem.
    pub skip: HashSet<usize>,
    /// Esses e os que têm uma parte que substitui.
    pub held: HashSet<usize>,
}

impl Found {
    pub fn add(&mut self, job: &Job, i: usize, name: &str) {
        // O que está saindo do pacote na mesma mudança não é substituído.
        if !job.removes(name) {
            self.names.push(name.to_owned());
            self.skip.insert(i);
            self.held.insert(i);
        }
    }

    /// Para os formatos em que o nome no pacote é o próprio caminho do arquivo.
    fn by_path(job: &Job, fold: bool) -> Result<Self, RustyRarError> {
        let key = |p: &str| if fold { p.to_lowercase() } else { p.to_owned() };
        let listing = crate::list_archive(job.path, job.password)?;
        let known: HashMap<String, &str> = listing.entries.iter().filter(|e| !e.is_dir).map(|e| (key(&e.path), e.path.as_str())).collect();
        let mut found = Self::default();
        for (i, item) in job.items.iter().enumerate().filter(|x| !x.1.is_dir) {
            if let Some(name) = known.get(&key(&job.place(item))) {
                found.add(job, i, name);
            }
        }
        Ok(found)
    }
}

#[derive(Default)]
pub(crate) struct Report {
    pub replaced: u64,
    pub added: u64,
    pub removed: u64,
    pub notes: Vec<String>,
}

impl Report {
    pub fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    /// O que muda num .ff do BO2 que tinha a assinatura do jogo.
    pub fn unsigned(&mut self) {
        self.note(tr(
            "O .ff novo não tem a assinatura digital do jogo, que só a produtora pode fazer. O Plutonium aceita, mas o Black Ops II original recusa.",
            "The new .ff does not have the game's digital signature, which only the publisher can create. Plutonium accepts it, but the original Black Ops II refuses it.",
        ));
        self.note(tr(
            "Não mude o nome deste .ff pelo Windows: ele só abre com o nome que tem agora. Para renomear, use Ferramentas > Renomear pacote.",
            "Do not rename this .ff in Windows: it only opens under its current name. To rename it, use Tools > Rename package.",
        ));
    }

    pub fn count(&mut self, replaced: bool) {
        if replaced { self.replaced += 1 } else { self.added += 1 }
    }
}

pub(crate) fn extension(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or_else(String::new, |x| x.1.to_lowercase())
}

/// O caminho sem a extensão, em minúsculas.
pub(crate) fn stem(path: &str) -> String {
    let lower = path.to_lowercase();
    match lower.rsplit_once('.') {
        Some((stem, ext)) if !ext.contains('/') => stem.to_owned(),
        _ => lower,
    }
}

/// Acha o item do pacote que um arquivo do disco vem substituir.
#[derive(Default)]
pub(crate) struct Lookup {
    paths: HashMap<String, usize>,
    names: HashMap<String, Vec<usize>>,
}

impl Lookup {
    pub fn add(&mut self, key: String, i: usize) {
        let name = self.names.entry(key.rsplit('/').next().unwrap_or_default().to_owned()).or_default();
        if !name.contains(&i) {
            name.push(i);
        }
        self.paths.entry(key).or_insert(i);
    }

    pub fn exact(&self, key: &str) -> Option<usize> {
        self.paths.get(key).copied()
    }

    /// `key` normaliza um caminho do mesmo jeito que as chaves. Com `anywhere`, o item pode estar fora
    /// da pasta aberta: vale o caminho do arquivo no disco e, por último, o nome, se só um item o tiver.
    pub fn find(&self, job: &Job, item: &InputItem, anywhere: bool, key: &dyn Fn(&str) -> String) -> Result<Option<usize>, RustyRarError> {
        if let Some(&i) = self.paths.get(&key(&job.place(item))) {
            return Ok(Some(i));
        }
        if !anywhere {
            return Ok(None);
        }
        let disk = item.disk_path.to_string_lossy().replace('\\', "/");
        let parts: Vec<&str> = disk.split('/').collect();
        for from in 1..parts.len().saturating_sub(1) {
            if let Some(&i) = self.paths.get(&key(&parts[from..].join("/"))) {
                return Ok(Some(i));
            }
        }
        let name = parts.last().copied().unwrap_or_default();
        match self.names.get(&key(name)).map(Vec::as_slice) {
            Some([one]) => Ok(Some(*one)),
            Some([_, ..]) => Err(RustyRarError::Other(t!(
                "O pacote tem mais de um item chamado {name}. Abra a pasta do item certo e insira de novo.",
                "The package has more than one item named {name}. Open the folder of the right one and insert again."
            ))),
            _ => Ok(None),
        }
    }
}

/// Extensões de imagem que viram IWI.
pub(crate) fn is_picture(ext: &str) -> bool {
    matches!(ext, "iwi" | "dds" | "png" | "jpg" | "jpeg" | "bmp" | "tga" | "gif" | "webp" | "tif" | "tiff")
}

/// Extensões de som que o CODRAR lê e grava no formato do jogo.
pub(crate) fn is_sound(ext: &str) -> bool {
    matches!(ext, "wav" | "xwma" | "flac" | "mp3" | "ogg" | "oga" | "m4a" | "aac" | "aif" | "aiff" | "caf" | "wma")
}

/// O nome sem a extensão, se ela for uma das que `kind` reconhece, com a do jogo no lugar.
pub(crate) fn renamed(name: &str, kind: fn(&str) -> bool, ext: &str) -> Option<String> {
    let old = extension(name);
    kind(&old).then(|| format!("{}.{ext}", &name[..name.len() - old.len() - 1]))
}

/// Lê um som comum. `name` diz a extensão.
pub(crate) fn to_pcm(name: &str, data: &[u8]) -> Result<Pcm, RustyRarError> {
    sound::read(data, &extension(name)).map_err(|e| {
        RustyRarError::Other(t!("{name} não é um som que o CODRAR saiba ler: use WAV, FLAC, MP3, OGG, M4A ou AIFF. {e}", "{name} is not a sound that CODRAR can read: use WAV, FLAC, MP3, OGG, M4A or AIFF. {e}"))
    })
}

/// A imagem no IWI de um jogo: versão 6 no WaW, 13 no BO1 e 27 no BO2.
pub(crate) fn to_iwi(name: &str, data: &[u8], version: u8, like: Option<&[u8]>) -> Result<Vec<u8>, RustyRarError> {
    let fail = |e: &dyn std::fmt::Display| RustyRarError::Other(format!("{name}: {e}"));
    if codrar_formats::image::is_image(data) {
        return iwi::convert(data, version, like).map_err(|e| fail(&e));
    }
    let img = decode_common(name, data).map_err(|e| fail(&e))?;
    iwi::encode(&img, version, like).map_err(|e| fail(&e))
}

/// PNG, JPG, BMP, TGA, GIF, WEBP e TIFF. O TGA não tem marca no começo: vale a extensão.
fn decode_common(name: &str, data: &[u8]) -> Result<Image, image::ImageError> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()?;
    if reader.format().is_none() {
        if let Some(f) = image::ImageFormat::from_extension(extension(name)) {
            reader.set_format(f);
        }
    }
    let i = reader.decode()?.into_rgba8();
    Ok(Image { width: i.width() as usize, height: i.height() as usize, rgba: i.into_raw(), label: String::new() })
}

/// Arquivo provisório, apagado se não virar o pacote.
pub(crate) struct Staged(pub PathBuf, bool);
impl Staged {
    pub fn new(path: PathBuf) -> Self {
        Self(path, true)
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        if self.1 {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_dir_all(pending::companions(&self.0));
        }
    }
}

pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Um antivírus ou o Google Drive podem segurar o arquivo por um instante.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if tries < 15 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            r => return r,
        }
    }
}

/// Põe o pacote novo no lugar do original. Um `.bak` que já exista é o original de verdade, e fica.
pub(crate) fn swap(path: &Path, new: &Path, backup: bool) -> Result<Option<PathBuf>, RustyRarError> {
    let copy = beside(path, ".bak");
    if !backup || copy.exists() || !path.exists() {
        rename(new, path)?;
        return Ok((backup && copy.exists()).then_some(copy));
    }
    rename(path, &copy)?;
    if let Err(e) = rename(new, path) {
        rename(&copy, path)?;
        return Err(e.into());
    }
    Ok(Some(copy))
}

/// Tamanho e data de um pacote, para saber se outro programa mexeu nele.
pub type Stamp = (u64, Option<SystemTime>);

pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    fs::metadata(path).map(|m| (m.len(), m.modified().ok()))
}

/// No mesmo disco, o segundo nome não ocupa espaço nem tempo.
pub(crate) fn duplicate(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ())).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })
}

pub fn change_package(opts: &ChangeOptions, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<ChangeSummary, RustyRarError> {
    let started = Instant::now();
    let path = std::path::absolute(&opts.archive)?;
    let format = detect_format(&path)?;
    // Uma mudança que ainda não foi aplicada é o ponto de partida da próxima.
    let source = pending::live(&path);
    let before = stamp(&source)?;
    let refuse = |m: &str| Err(RustyRarError::Other(m.to_owned()));
    if fs::metadata(&path)?.permissions().readonly() {
        return refuse(tr("Este pacote está marcado como somente leitura no Windows.", "This package is marked as read-only in Windows."));
    }
    let remove: HashSet<String> = opts.remove.iter().map(|r| r.replace('\\', "/").trim_end_matches('/').to_owned()).collect();
    let inside = !(opts.rename.is_empty() && opts.sounds.is_empty() && opts.tunes.is_empty() && opts.graft.is_none() && opts.model.is_none() && opts.read.is_empty());
    let (mut items, _) = if opts.inputs.is_empty() && (inside || !remove.is_empty() || !opts.placed.is_empty() || !opts.louder.is_empty()) { Default::default() } else { collect_input_items(&opts.inputs)? };
    for (file, place) in &opts.placed {
        items.push(InputItem { disk_path: file.clone(), archive_path: normalize_archive_entry_path(place)?, is_dir: false, size: fs::metadata(file)?.len() });
    }
    let work = crate::tools::TempDir::new()?;
    for (i, (entry, gain)) in opts.louder.iter().enumerate() {
        cancel.check()?;
        tracker.set_current_file(entry.clone());
        if !matches!(extension(entry).as_str(), "wav" | "flac") {
            return Err(RustyRarError::Other(t!("{entry} não pode mudar de volume dentro do pacote. Salve o som em WAV e insira de novo.", "{entry} cannot change its volume inside the package. Save the sound as WAV and insert it again.")));
        }
        let data = crate::read_entry(&path, entry, opts.password.as_deref(), usize::MAX - 1)?.0;
        let pcm = codrar_formats::audio::decode(&data)?.into_pcm()?.louder(*gain);
        // No pacote, a extensão continua a mesma.
        let flac = extension(entry) == "flac";
        let file = work.path().join(format!("{i}.{}", if flac { "flac" } else { "wav" }));
        fs::write(&file, if flac { pcm.to_flac() } else { pcm.to_wav() })?;
        items.push(InputItem { size: fs::metadata(&file)?.len(), disk_path: file, archive_path: normalize_archive_entry_path(entry)?, is_dir: false });
    }
    if remove.is_empty() && !inside && (!items.iter().any(|i| !i.is_dir) && matches!(format, ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile) || items.is_empty()) {
        return refuse(tr("Não há arquivos para inserir.", "There are no files to insert."));
    }
    let real = |p: &Path| fs::canonicalize(p).ok();
    if items.iter().any(|i| !i.is_dir && i.disk_path.file_name() == path.file_name() && real(&i.disk_path) == real(&path)) {
        return refuse(tr("Um pacote não pode ser inserido nele mesmo.", "A package cannot be inserted into itself."));
    }
    let folder = if opts.folder.trim_matches(['/', '\\']).is_empty() { String::new() } else { normalize_archive_entry_path(&opts.folder)?.trim_end_matches('/').to_owned() };

    let mut staged = Staged::new(opts.into.clone().unwrap_or_else(|| beside(&path, &format!(".codrar-{}", std::process::id()))));
    let skip = opts.existing == Existing::Skip;
    let password = opts.password.as_deref().filter(|p| !p.is_empty());
    tracker.set_current_file(tr("Lendo o pacote", "Reading the package"));
    let mut stay: HashSet<String> = opts.stay.iter().cloned().collect();
    let mut skipped = Vec::new();
    while opts.existing != Existing::Replace && items.iter().any(|i| !i.is_dir) {
        let job = Job { path: &source, items: &items, folder: &folder, exact: opts.exact, keep_text: opts.keep_text, skip, remove: &remove, stay: &stay, password, out: &staged.0, tracker, cancel, game: opts.game };
        let mut found = match format {
            ArchiveFormat::Zip => zip_fmt::existing(&job, path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iwd")))?,
            ArchiveFormat::SevenZ => Found::by_path(&job, true)?,
            ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => Found::by_path(&job, false)?,
            ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::existing(&job, format)?,
            _ => Found::default(),
        };
        if !skip && !found.names.is_empty() {
            found.names.sort_unstable();
            found.names.dedup();
            return Err(RustyRarError::Replaces { names: found.names, others: found.skip.len() < job.files().count() });
        }
        skipped = found.held.iter().map(|&i| items[i].disk_path.clone()).collect();
        // Um item movido que não entra continua onde estava, e aí ele também conta como existente.
        let size = stay.len();
        if !remove.is_empty() && !opts.moved.is_empty() {
            match origins(&path, password, &opts.moved, &skipped) {
                Some(items) => stay.extend(items),
                None => return refuse(tr("Não dá para pular estes itens ao mover. Escolha Substituir, ou copie e cole.", "These items cannot be skipped when moving. Choose Replace, or copy and paste.")),
            }
        }
        if stay.len() > size {
            continue;
        }
        // A pasta de um arquivo pulado já existe no pacote.
        let gone: Vec<String> = found.skip.iter().map(|&i| items[i].archive_path.clone()).collect();
        let mut i = 0;
        items.retain(|item| {
            i += 1;
            !found.skip.contains(&(i - 1)) && !(item.is_dir && gone.iter().any(|g| g.starts_with(&format!("{}/", item.archive_path))))
        });
        if items.is_empty() && (remove.is_empty() || !opts.moved.is_empty()) {
            return Ok(ChangeSummary { skipped, ..ChangeSummary::default() });
        }
        break;
    }
    let job = Job { path: &source, items: &items, folder: &folder, exact: opts.exact, keep_text: opts.keep_text, skip, remove: &remove, stay: &stay, password, out: &staged.0, tracker, cancel, game: opts.game };
    let report = match format {
        _ if !opts.rename.is_empty() => crate::rename::rename(&job, format, &opts.rename)?,
        _ if let Some(g) = &opts.graft => cod_fmt::graft(&job, format, g, opts.existing)?,
        _ if let Some(m) = &opts.model => cod_fmt::add_model(&job, format, m)?,
        _ if !opts.read.is_empty() => cod_fmt::read_more(&job, format, &opts.read)?,
        _ if inside => cod_fmt::change_sounds(&job, format, &opts.sounds, &opts.tunes)?,
        ArchiveFormat::Zip => zip_fmt::change(&job, path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iwd")))?,
        ArchiveFormat::SevenZ => sevenz_fmt::change(&job)?,
        ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst => tar_fmt::change(&job, format)?,
        ArchiveFormat::Ipak | ArchiveFormat::SoundBank | ArchiveFormat::FastFile => cod_fmt::change(&job, format)?,
        ArchiveFormat::Rar => return refuse(tr("Pacotes RAR só podem ser lidos. Extraia os arquivos e compacte em ZIP ou 7z para mudar o conteúdo.", "RAR packages can only be read. Extract the files and pack them as ZIP or 7z to change the contents.")),
        ArchiveFormat::Gz | ArchiveFormat::Zst => return refuse(tr("Este formato guarda um arquivo só, então não dá para inserir outros.", "This format holds a single file, so others cannot be inserted.")),
    };
    let mut summary = ChangeSummary { replaced: report.replaced, added: report.added, removed: report.removed, notes: report.notes, skipped, ..ChangeSummary::default() };
    // Sem mudança nenhuma, o pacote fica como está.
    if staged.0.exists() {
        cancel.check()?;
        fs::File::options().write(true).open(&staged.0)?.sync_all()?;
        if stamp(&source)? != before {
            return refuse(tr("Outro programa mudou este pacote durante a inserção. Nada foi gravado.", "Another program changed this package during the insertion. Nothing was written."));
        }
        // O que acompanhava a versão anterior segue com a nova.
        pending::carry(&source, &staged.0)?;
        if opts.into.is_some() {
            staged.1 = false;
            summary.stamp = (source == path).then_some(before);
            summary.version = opts.into.clone();
            pending::set(&path, opts.into.clone());
        } else {
            cod_fmt::close();
            pending::place(&staged.0, &path, opts.backup, None, tracker, cancel)?;
            summary.backup = swap(&path, &staged.0, opts.backup)?;
            // O arquivo já tem também o que estava por aplicar.
            pending::set(&path, None);
        }
    }
    tracker.finish();
    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(summary)
}
