//! Insere arquivos num FastFile. O Linker do OpenAssetTools remonta a zona com os itens originais, que
//! ele copia do próprio FF, e com os arquivos novos. O leitor do CODRAR confere o resultado: tudo o que
//! não foi mudado precisa continuar igual.
mod aliases;
mod graft;
mod convert;
mod hits;
mod shape;

pub(super) use graft::read_list;
pub use graft::stays;
pub(crate) use shape::read_model;

use super::*;
use crate::formats::InputItem;
use crate::change::{Found, NewItem, Job, Lookup, Report, extension, is_picture, is_sound, renamed, to_iwi, to_pcm};
use codrar_formats::{audio::Pcm, sound};

const LINKER: [(&str, &[u8]); 1] = [("Linker.exe.zst", include_bytes!("../../../assets/oat/Linker.exe.zst"))];

/// Pasta em que o Linker procura os arquivos de cada tipo.
const FOLDERS: [(&str, &str); 15] = [
    ("images", "image"),
    ("materials", "material"),
    ("xmodel", "xmodel"),
    ("xanim", "xanim"),
    ("physic", "physpreset"),
    ("physconstraints", "physconstraints"),
    ("lights", "lightdef"),
    ("weapons", "weapon"),
    ("attachment", "attachment"),
    ("attachmentunique", "attachmentunique"),
    ("camo", "camo"),
    ("leaderboards", "leaderboard"),
    ("vehicles", "vehicle"),
    ("zbarrier", "zbarrier"),
    ("localizedstrings", "localize"),
];

/// Pastas em que começa o nome de um script, menu ou tabela.
const ROOTS: [&str; 12] = ["maps", "clientscripts", "codescripts", "common_scripts", "animscripts", "animtrees", "aitype", "character", "soundaliases", "vision", "ui", "ui_mp"];

/// Partes que acompanham modelos e armas e não são itens do pacote.
const PARTS: [&str; 2] = ["model_export", "accuracy"];
const MESHES: [&str; 5] = ["glb", "gltf", "obj", "xmodel_export", "xmodel_bin"];

/// O lugar de um arquivo num .ff, a partir de uma pasta arrumada como a que o CODRAR extrai: a primeira pasta vira o tipo.
pub(in crate::formats) fn zone_path(game: ff::Game, rel: &str) -> String {
    let (first, rest) = rel.split_once('/').unwrap_or(("", rel));
    let ext = extension(rel);
    if ext == "str" {
        return format!("localize/{}", rel.rsplit('/').next().unwrap_or(rel));
    }
    if let Some((_, kind)) = FOLDERS.iter().find(|f| f.0.eq_ignore_ascii_case(first) && accepts(game, f.1)) {
        return format!("{kind}/{rest}");
    }
    let kind = kind_of(game, &ext);
    if MESHES.contains(&ext.as_str()) || kind.is_empty() || !first.is_empty() && accepts(game, first) { rel.to_owned() } else { format!("{kind}/{rel}") }
}

/// Se dá para saber que item um arquivo de um projeto vira. Os menus ficam para `piece`, que diz por que não entram em todos os jogos.
pub(in crate::formats) fn zone_fits(game: ff::Game, rel: &str) -> bool {
    let ext = extension(rel);
    let mut folders = rel.split('/').rev().skip(1);
    matches!(ext.as_str(), "str" | "menu")
        || is_picture(&ext)
        || MESHES.contains(&ext.as_str())
        || accepts(game, kind_of(game, &ext))
        || accepts(game, rel.split_once('/').map_or("", |x| x.0))
        || folders.any(|p| PARTS.iter().any(|x| p.eq_ignore_ascii_case(x)) || FOLDERS.iter().any(|f| p.eq_ignore_ascii_case(f.0) && accepts(game, f.1)))
}

/// O tipo de um item novo, quando só a extensão diz qual é. Vazio se nem ela.
fn kind_of(game: ff::Game, ext: &str) -> &'static str {
    match ext {
        "gsc" | "csc" if game == ff::Game::BlackOps2 => "script",
        "gsc" | "csc" | "cfg" | "vision" | "atr" | "txt" | "arena" | "shock" | "rmb" | "lua" | "graph" => "rawfile",
        "csv" => "stringtable",
        "menu" => "menulist",
        "ents" => "mapents",
        "qdb" => "qdb",
        "slug" => "slug",
        _ => "",
    }
}

fn accepts(game: ff::Game, kind: &str) -> bool {
    matches!(kind, "image" | "material" | "xmodel" | "xanim" | "physpreset" | "font" | "localize" | "weapon" | "rawfile" | "stringtable")
        || match game {
            ff::Game::WorldAtWar => matches!(kind, "menulist" | "mapents"),
            ff::Game::BlackOps => kind == "lightdef",
            ff::Game::BlackOps2 => matches!(
                kind,
                "physconstraints" | "lightdef" | "attachment" | "attachmentunique" | "camo" | "leaderboard" | "script" | "vehicle" | "zbarrier" | "qdb" | "slug"
            ),
        }
}

/// Tipos que só existem em JSON.
fn needs_json(kind: &str) -> bool {
    matches!(kind, "material" | "xmodel" | "camo" | "leaderboard" | "font")
}

fn raw_path(kind: &str, name: &str, json: bool) -> String {
    let n = clean_name(name);
    match kind {
        "image" => format!("images/{n}.{}", if name.starts_with('*') { "dds" } else { "iwi" }),
        "material" if name.starts_with('*') => format!("materials/generated/{}.json", name.split('(').next().unwrap_or_default().replace('*', "_")),
        "font" => format!("{}.json", n.rsplit_once('.').map_or(n.as_str(), |x| x.0)),
        "mapents" => format!("{n}.ents"),
        "localize" => format!("english/localizedstrings/{n}.str"),
        _ => match FOLDERS.iter().find(|f| f.1 == kind) {
            Some((folder, _)) if json || needs_json(kind) => format!("{folder}/{n}.json"),
            Some((folder, _)) => format!("{folder}/{n}"),
            None => n,
        },
    }
}

/// Chave de busca: as imagens valem com qualquer extensão que vira IWI, e os sons com qualquer uma que vira WAV.
fn key(path: &str) -> String {
    let lower = path.to_lowercase();
    renamed(&lower, is_picture, "iwi").or_else(|| renamed(&lower, is_sound, "wav")).unwrap_or(lower)
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn is_json(data: &[u8]) -> bool {
    data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data).iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{')
}

/// Texto em pares `chave\valor`, como `WEAPONFILE\displayName\...`.
fn is_info(data: &[u8]) -> bool {
    let head = data.iter().take_while(|c| c.is_ascii_uppercase()).count();
    head > 0 && data.get(head) == Some(&b'\\')
}

/// Um arquivo escolhido, já com o lugar dele na zona.
struct Piece {
    kind: String,
    name: String,
    old: Option<usize>,
}

/// Outro FF de onde saem os itens novos.
struct Donor<'a> {
    ff: &'a Path,
    /// Outros FF que só emprestam o que faltar.
    more: &'a [PathBuf],
    /// O que ele tem vale no lugar do que este FF já tinha.
    first: bool,
    /// Linhas a mais na lista da zona.
    lines: &'a [String],
    /// Os itens novos estão no disco, e este FF só tem o que eles usam.
    aside: bool,
}

/// Um som novo e o item cujo lugar ele toma.
struct Voice {
    old: usize,
    pcm: Pcm,
}

impl Item {
    /// Um som guardado dentro do FF, que pode ser trocado sem o Linker.
    fn is_voice(&self) -> bool {
        self.sound.is_some() || self.kind == "loadedsound" && !self.reference
    }
}

struct Target<'a> {
    fast: &'a FastFile,
    job: &'a Job<'a>,
    raw: PathBuf,
    /// Arquivos de apoio que vieram junto, pelo caminho.
    parts: Vec<(String, &'a Path)>,
}

impl Target<'_> {
    fn write(&self, rel: &str, data: &[u8]) -> Result<(), RustyRarError> {
        let to = sanitize_extract_path(&self.raw, rel)?;
        fs::create_dir_all(to.parent().unwrap_or(&self.raw))?;
        Ok(fs::write(to, data)?)
    }

    /// Procura um arquivo de apoio entre os escolhidos, perto do principal e, por fim, no próprio FF.
    fn part(&self, main: &Path, rel: &str, kind: &str) -> Result<bool, RustyRarError> {
        let lower = rel.to_lowercase().replace('\\', "/");
        let name = lower.rsplit('/').next().unwrap_or_default();
        let given = self.parts.iter().find(|p| p.0.ends_with(&lower)).or_else(|| self.parts.iter().find(|p| p.0.rsplit('/').next() == Some(name)));
        let mut from = given.map(|p| p.1.to_path_buf());
        from = from.or_else(|| main.ancestors().skip(1).take(6).map(|a| a.join(rel)).find(|p| p.is_file()));
        if from.is_none() && self.fast.items.iter().any(|i| i.kind == kind && !i.reference) {
            self.fast.dump(&[kind], None, self.job.cancel)?;
            from = Some(self.fast.out().join(rel)).filter(|p| p.is_file());
        }
        let Some(from) = from else { return Ok(false) };
        self.write(rel, &fs::read(from)?)?;
        Ok(true)
    }
}

impl FastFile {
    /// Diz por que um item não pode ser gravado de novo, se for o caso.
    pub(in crate::formats) fn rewritable(&self, i: usize) -> Result<(), RustyRarError> {
        let item = &self.items[i];
        if item.reference {
            return other(tr("Este item é só uma referência: o conteúdo está em outro pacote do jogo.", "This item is only a reference: its content is in another game package."));
        }
        // Um menu volta para o pacote dentro de uma lista de menus só dele.
        if !accepts(self.game, &item.kind) && !(self.game == ff::Game::WorldAtWar && item.kind == "menu") {
            let kind = &item.kind;
            return Err(RustyRarError::Other(t!("Itens do tipo {kind} só podem ser lidos: não há conversor que os monte de volta.", "Items of type {kind} can only be read: there is no converter to build them back.")));
        }
        Ok(())
    }

    /// O lugar de um arquivo de texto novo, a partir da pasta aberta: a primeira pasta é o tipo do item.
    pub(in crate::formats) fn home(&self, folder: &str, name: &str) -> Result<NewItem, RustyRarError> {
        let open = folder.split('/').next().unwrap_or_default();
        let kind = match extension(name).as_str() {
            "gsc" | "csc" if self.game == ff::Game::BlackOps2 => "script",
            "csv" => "stringtable",
            "str" => "localize",
            "menu" if self.game == ff::Game::WorldAtWar => "menulist",
            "menu" => return other(tr("Menus do Black Ops e do Black Ops II ainda não podem ser criados, porque não há conversor para eles.", "Black Ops and Black Ops II menus cannot be created yet, because there is no converter for them.")),
            // Num material, modelo ou arma, o JSON é o próprio item.
            "json" if accepts(self.game, open) && !matches!(open, "image" | "script" | "stringtable" | "localize" | "menulist" | "mapents") => open,
            _ => "rawfile",
        };
        let mut base = if open == kind { folder } else { kind };
        if kind == "menulist" && !name.starts_with("ui/") && !name.starts_with("ui_mp/") && !matches!(folder.split('/').nth(1), Some("ui" | "ui_mp")) {
            base = "menulist/ui";
        }
        Ok(NewItem {
            path: format!("{base}/{name}"),
            empty: matches!(kind, "script" | "rawfile" | "stringtable" | "menulist"),
            // Um arquivo de textos vira um item por código.
            many: kind == "localize",
        })
    }

    /// Os itens pelo caminho na lista e pelo nome do arquivo que a extração grava. Os menus têm uma lista só deles.
    fn lookups(&self) -> (Lookup, Lookup) {
        let (mut lookup, mut menus) = (Lookup::default(), Lookup::default());
        for (i, item) in self.items.iter().enumerate() {
            let to = if item.kind == "menulist" { &mut menus } else { &mut lookup };
            let mut keys = vec![item.display.to_lowercase()];
            if item.sound.is_none() && accepts(self.game, &item.kind) {
                keys.extend([raw_path(&item.kind, &item.name, false), raw_path(&item.kind, &item.name, true)].map(|p| key(&p)));
            } else if item.is_voice() {
                // Na extração, os sons do WaW saem na pasta `sound`.
                keys.extend([clean_name(&item.name), format!("sound/{}", clean_name(&item.name))]);
            }
            keys.into_iter().for_each(|k| to.add(key(&k), i));
        }
        (lookup, menus)
    }

    /// Os itens de onde vieram arquivos que `extract` gravou. Nada se um deles não é um item só.
    pub(in crate::formats) fn items_of(&self, files: &[String]) -> Option<Vec<String>> {
        let (lookup, menus) = self.lookups();
        files.iter().map(|f| Some(self.items[lookup.exact(&key(f)).or_else(|| menus.exact(&key(f)))?].display.clone())).collect()
    }

    /// Os menus deste FF que um arquivo de menu define de novo.
    fn menus_in(&self, text: &str) -> Vec<&Item> {
        let words = |l: &str| l.trim().split_once(char::is_whitespace).map(|(k, v)| (k.to_lowercase(), v.trim().trim_matches('"').to_lowercase()));
        let names: HashSet<String> = text.lines().filter_map(words).filter(|w| w.0 == "name").map(|w| w.1).collect();
        self.items.iter().filter(|i| i.kind == "menu" && !i.reference && names.contains(&i.name.to_lowercase())).collect()
    }

    /// O texto de tradução com esse código, se o conteúdo dele está neste FF.
    fn text(&self, code: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.kind == "localize" && !i.reference && i.name == code)
    }

    /// Os itens que os arquivos novos substituiriam.
    pub(in crate::formats) fn existing(&self, job: &Job) -> Result<Found, RustyRarError> {
        let (lookup, menus) = self.lookups();
        let mut found = Found::default();
        let mut parts = Vec::new();
        for (i, item) in job.items.iter().enumerate().filter(|x| !x.1.is_dir) {
            job.cancel.check()?;
            if is_part(item) {
                parts.push(i);
                continue;
            }
            let piece = self.piece(job, item, &lookup, &menus)?;
            if piece.kind == "localize" {
                // Um arquivo de textos pode ter alguns que já existem e outros novos.
                let Some(text) = translation(&fs::read(&item.disk_path)?) else { continue };
                let codes: Vec<&str> = references(&text).collect();
                let old: Vec<&Item> = codes.iter().filter_map(|c| self.text(c)).collect();
                old.iter().for_each(|o| found.add(job, i, &o.display));
                if old.len() < codes.len() {
                    found.skip.remove(&i);
                }
            } else if let Some(o) = piece.old.map(|o| &self.items[o]).filter(|o| !o.reference) {
                found.add(job, i, &o.display);
            } else if piece.kind == "menulist" {
                let mut text = String::from_utf8_lossy(&fs::read(&item.disk_path)?).into_owned();
                // Os menus que ele carrega e que estão perto dele no disco entram junto.
                for rel in loaded_menus(&text) {
                    if let Some(near) = item.disk_path.ancestors().skip(1).take(6).map(|a| a.join(&rel)).find(|p| p.is_file()) {
                        text.push_str(&String::from_utf8_lossy(&fs::read(near)?));
                    }
                }
                self.menus_in(&text).iter().for_each(|m| found.add(job, i, &m.display));
            }
        }
        // As malhas acompanham os modelos: sem nenhum, não há o que inserir.
        if found.skip.len() + parts.len() == job.files().count() {
            found.skip.extend(parts);
        }
        Ok(found)
    }

    /// Decide que item um arquivo é, pelo lugar em que foi solto, pelo caminho dele no disco ou pela extensão.
    fn piece(&self, job: &Job, item: &InputItem, lookup: &Lookup, menus: &Lookup) -> Result<Piece, RustyRarError> {
        let file = &item.archive_path;
        let ext = extension(file);
        let refuse = |m: String| Err(RustyRarError::Other(m));
        let made = |kind: &str, name: &str, old| Ok(Piece { kind: kind.to_owned(), name: name.to_owned(), old });
        let root = job.folder.is_empty() && !job.exact;
        let disk = item.disk_path.to_string_lossy().replace('\\', "/");
        let parts: Vec<&str> = disk.split('/').collect();
        let place = job.place(item);
        // Caminho a partir de uma pasta conhecida, no pacote ou no disco.
        let rooted = |roots: &[&str]| -> Option<String> {
            [place.split('/').collect::<Vec<_>>(), parts.clone()].iter().find_map(|p| {
                let at = p[..p.len() - 1].iter().rposition(|c| roots.iter().any(|r| c.eq_ignore_ascii_case(r)))?;
                Some(p[at..].join("/"))
            })
        };

        if ext == "str" {
            let name = file.rsplit('/').next().unwrap_or(file);
            return made("localize", &name[..name.len() - 4], None);
        }
        if ext == "menu" {
            if self.game != ff::Game::WorldAtWar {
                return refuse(t!("{file}: menus do Black Ops e do Black Ops II ainda não podem ser inseridos, porque não há conversor para eles.", "{file}: Black Ops and Black Ops II menus cannot be inserted yet, because there is no converter for them."));
            }
            if let Some(i) = menus.find(job, item, true, &key)? {
                return made("menulist", &self.items[i].name, Some(i));
            }
            let name = rooted(&["ui", "ui_mp"]).unwrap_or_else(|| format!("ui/{}", file.rsplit('/').next().unwrap_or(file)));
            return made("menulist", &name, None);
        }
        if ext == "json" && rooted(&["images", "image"]).is_some() {
            return refuse(t!(
                "{file} só descreve uma imagem: os pixels dela não estão no pacote de onde ela saiu. Insira a imagem em .iwi, .dds, .png, .jpg, .tga ou .bmp.",
                "{file} only describes an image: its pixels are not in the package it came from. Insert the image as .iwi, .dds, .png, .jpg, .tga or .bmp."
            ));
        }
        if is_sound(&ext) {
            if self.game == ff::Game::BlackOps2 {
                return refuse(t!("{file}: para criar um som novo neste .ff, use Ferramentas > Adicionar sons novos. Para trocar um som que já existe, abra o banco .sabs ou .sabl dele e insira o áudio lá.", "{file}: to create a new sound in this .ff, use Tools > Add new sounds. To replace a sound that already exists, open its .sabs or .sabl bank and insert the audio there."));
            }
            return match lookup.find(job, item, true, &key)?.filter(|&i| self.items[i].is_voice()) {
                Some(i) => made(&self.items[i].kind, &self.items[i].name, Some(i)),
                None => refuse(t!(
                    "Este .ff não tem dentro dele um som chamado {file}. Para trocar um som, dê ao arquivo o nome dele. Para criar um som novo, use Ferramentas > Adicionar sons novos.",
                    "This .ff has no sound named {file} inside it. To replace a sound, give the file its name. To create a new sound, use Tools > Add new sounds."
                )),
            };
        }
        // Num caminho exato, um item de mesmo nome em outra pasta não é o mesmo item.
        if let Some(i) = lookup.find(job, item, root || file.contains('/') && !job.exact, &key)? {
            let old = &self.items[i];
            if !accepts(self.game, &old.kind) {
                return refuse(t!(
                    "{file} corresponde a {}, e itens desse tipo não podem ser inseridos em um FastFile: não há conversor que os monte de volta.",
                    "{file} matches {}, and items of that type cannot be inserted into a FastFile: there is no converter to build them back.",
                    old.display
                ));
            }
            return made(&old.kind, &old.name, Some(i));
        }

        // Item novo. A pasta aberta diz o tipo; na raiz, vale a pasta de onde o arquivo veio.
        let without = |name: &str, kind: &str| {
            let ext = extension(name);
            let cut = kind == "image" && is_picture(&ext) || kind != "rawfile" && ext == "json" || kind == "mapents" && ext == "ents";
            if cut { name[..name.len() - ext.len() - 1].to_owned() } else { name.to_owned() }
        };
        if is_picture(&ext) {
            let folders = ["images", "image"];
            let name = rooted(&folders).and_then(|p| p.split_once('/').map(|x| x.1.to_owned())).unwrap_or_else(|| file.rsplit('/').next().unwrap_or(file).to_owned());
            return made("image", &without(&name, "image"), None);
        }
        if let Some((kind, rest)) = place.split_once('/').filter(|_| !root) {
            let known = self.items.iter().any(|i| i.kind == kind) || accepts(self.game, kind);
            if known && !accepts(self.game, kind) {
                return refuse(t!("Itens do tipo {kind} não podem ser inseridos em um FastFile: não há conversor que os monte.", "Items of type {kind} cannot be inserted into a FastFile: there is no converter to build them."));
            }
            if known {
                return made(kind, &without(rest, kind), None);
            }
        }
        let folders: Vec<&str> = FOLDERS.iter().map(|f| f.0).collect();
        if let Some((folder, rest)) = rooted(&folders).as_deref().and_then(|p| p.split_once('/')) {
            let kind = FOLDERS.iter().find(|f| f.0.eq_ignore_ascii_case(folder)).map_or("", |f| f.1);
            if accepts(self.game, kind) {
                return made(kind, &without(rest, kind), None);
            }
        }
        let kind = kind_of(self.game, &ext);
        if !accepts(self.game, kind) {
            return refuse(t!(
                "Não dá para saber que tipo de item é {file}. Abra no programa a pasta do tipo certo (por exemplo, material ou weapon) e insira o arquivo lá.",
                "There is no way to tell what kind of item {file} is. Open the folder of the right type in the program (material or weapon, for example) and insert the file there."
            ));
        }
        made(kind, &without(&rooted(&ROOTS).unwrap_or_else(|| file.clone()), kind), None)
    }

    pub(in crate::formats) fn change(&self, job: &Job) -> Result<Report, RustyRarError> {
        let refuse = |m: String| Err(RustyRarError::Other(m));
        let mut report = Report::default();
        let zone = self.zone().map_err(|e| RustyRarError::Other(t!("Este FastFile tem algo que o CODRAR não consegue conferir depois de gravar, então nada foi inserido. {e}", "This FastFile has something that CODRAR cannot check after writing, so nothing was inserted. {e}")))?;
        let stem = file_stem(job.path);
        let (lookup, menus) = self.lookups();

        let leaving: HashSet<usize> = (0..self.items.len()).filter(|&i| job.removes(&self.items[i].display)).collect();
        if let Some(i) = leaving.iter().find(|&&i| self.items[i].sound.is_some()) {
            return refuse(t!(
                "{} fica dentro do banco de sons deste .ff e não pode ser apagado sozinho.",
                "{} is stored inside the sound bank of this .ff and cannot be deleted on its own.",
                self.items[*i].display
            ));
        }

        if job.files().next().is_none() && (0..self.items.len()).all(|i| self.items[i].reference || leaving.contains(&i)) {
            return refuse(tr("Um .ff não pode ficar vazio. Deixe pelo menos um item com conteúdo.", "A .ff cannot be left empty. Keep at least one item with content.").into());
        }

        let work = TempDir::new()?;
        let (parts, main): (Vec<&InputItem>, Vec<&InputItem>) = job.files().partition(|i| is_part(i));
        if main.is_empty() && !parts.is_empty() {
            return refuse(tr("Estas malhas fazem parte de um modelo. Insira junto o .json do modelo que as usa.", "These meshes are part of a model. Insert the .json of the model that uses them as well.").into());
        }
        let target = Target {
            fast: self,
            job,
            raw: work.path().join("raw"),
            parts: parts.iter().map(|i| (i.disk_path.to_string_lossy().replace('\\', "/").to_lowercase(), i.disk_path.as_path())).collect(),
        };
        fs::create_dir_all(&target.raw)?;

        let mut pieces: Vec<Piece> = Vec::new();
        let mut voices: Vec<Voice> = Vec::new();
        let mut scripts: Vec<(String, Vec<u8>)> = Vec::new();
        // Os que, depois de conferidos, entram em texto.
        let mut plain: HashSet<String> = HashSet::new();
        // Textos que criam outros itens: menus e traduções.
        let (mut menu_text, mut local_text) = (String::new(), String::new());
        for item in main {
            job.cancel.check()?;
            let file = &item.archive_path;
            job.tracker.set_current_file(t!("Convertendo {file}", "Converting {file}"));
            let mut piece = self.piece(job, item, &lookup, &menus)?;
            let mut data = fs::read(&item.disk_path)?;
            if let Some(old) = piece.old.filter(|&i| self.items[i].is_voice()) {
                if voices.iter().any(|v| v.old == old) {
                    return refuse(t!("Dois dos arquivos escolhidos entrariam como {}.", "Two of the chosen files would be inserted as {}.", piece.name));
                }
                voices.push(Voice { old, pcm: to_pcm(file, &data)? });
                report.count(true);
                continue;
            }
            // Um texto solto, como os que o CODRAR extrai, vira um arquivo de tradução próprio.
            if piece.kind == "localize" {
                let mut text = translation(&data).ok_or_else(|| RustyRarError::Other(t!("{file} não é um arquivo de textos do jogo. Ele precisa ter linhas REFERENCE e LANG_ENGLISH.", "{file} is not a game text file. It needs REFERENCE and LANG_ENGLISH lines.")))?;
                if piece.old.is_some() {
                    piece = Piece { kind: piece.kind, name: format!("codrar_{}", pieces.len()), old: None };
                }
                if job.skip {
                    text = without(&text, &|r| self.text(r).is_some());
                }
                let known = |r: &str| self.items.iter().any(|i| i.kind == "localize" && i.name == r);
                references(&text).for_each(|r| report.count(known(r)));
                local_text.push_str(&text);
                data = text.chars().map(one_byte).collect();
            } else {
                report.count(piece.old.is_some() || piece.kind == "menulist" && !self.menus_in(&String::from_utf8_lossy(&data)).is_empty());
            }
            if pieces.iter().any(|p| p.kind == piece.kind && p.name.eq_ignore_ascii_case(&piece.name)) {
                return refuse(t!("Dois dos arquivos escolhidos entrariam como {}.", "Two of the chosen files would be inserted as {}.", piece.name));
            }
            let (kind, name) = (piece.kind.as_str(), piece.name.as_str());
            if needs_json(kind) && !is_json(&data) {
                return refuse(t!("{file}: itens do tipo {kind} entram como .json, no formato em que o CODRAR os extrai.", "{file}: items of type {kind} are inserted as .json, in the format CODRAR extracts them."));
            }
            // Numa arma e nos itens parecidos, o último valor vai até o fim do arquivo: uma linha a mais estragaria ele.
            if kind != "rawfile" && is_info(&data) {
                data.truncate(data.trim_ascii_end().len());
            }
            if data.contains(&0) && !matches!(kind, "image" | "rawfile" | "script" | "xanim" | "lightdef" | "qdb" | "slug") {
                return refuse(t!("{file} não é um texto, e itens do tipo {kind} entram como texto.", "{file} is not text, and items of type {kind} are inserted as text."));
            }
            match kind {
                "image" => {
                    let Some(iwi) = self.picture(job, &zone, file, &piece, &data, &mut report)? else {
                        report.replaced -= 1;
                        continue;
                    };
                    target.write(&raw_path(kind, name, false), &iwi)?;
                }
                "script" if !crate::gsc::is_compiled(&data) => {
                    let name = name.replace('\\', "/");
                    if let Some(old) = piece.old.filter(|&i| job.keep_text && !self.items[i].reference) {
                        let was = self.read(old, job.cancel)?;
                        if !was.trim_ascii().is_empty() && !crate::gsc::is_compiled(&was) {
                            plain.insert(name.clone());
                        }
                    }
                    scripts.push((name, data));
                }
                "script" => {
                    crate::gsc::fits(name, &data)?;
                    target.write(&raw_path(kind, name, false), &data)?;
                }
                "xmodel" => {
                    target.write(&raw_path(kind, name, true), &data)?;
                    for mesh in meshes(&data) {
                        if !target.part(&item.disk_path, &mesh, "xmodel")? {
                            return refuse(t!("O modelo {file} usa {mesh}, que não foi encontrado. Insira esse arquivo junto com o .json.", "The model {file} uses {mesh}, which was not found. Insert that file together with the .json."));
                        }
                    }
                }
                "weapon" => {
                    target.write(&raw_path(kind, name, is_json(&data)), &data)?;
                    for rel in weapon_parts(&String::from_utf8_lossy(&data)) {
                        // Se faltar mesmo, o Linker diz o que é.
                        target.part(&item.disk_path, &rel, "weapon")?;
                    }
                }
                "menulist" => {
                    let text = String::from_utf8_lossy(&data).into_owned();
                    target.write(name, &data)?;
                    self.linked_menus(&target, &pieces, &item.disk_path, &text, &mut menu_text)?;
                    menu_text.push_str(&text);
                }
                _ => target.write(&raw_path(kind, name, is_json(&data)), &data)?,
            }
            pieces.push(piece);
        }
        if !scripts.is_empty() {
            job.tracker.set_current_file(tr("Compilando os scripts", "Compiling the scripts"));
            for ((name, text), data) in scripts.iter().zip(crate::gsc::compile_all(&scripts, job.cancel)?) {
                target.write(&clean_name(name), if plain.contains(name) { text } else { &data })?;
            }
        }
        // Um arquivo que entra no lugar do item que sairia conta como troca.
        let leaving: HashSet<usize> = leaving.into_iter().filter(|i| !pieces.iter().any(|p| p.old == Some(*i)) && !voices.iter().any(|v| v.old == *i)).collect();
        if pieces.is_empty() && leaving.is_empty() && voices.is_empty() {
            return Ok(report);
        }

        // O que outro item ainda usa não pode sumir da zona: fica como referência, sem conteúdo.
        let mut cited = HashSet::new();
        let mut pass = 0;
        let open = |built: &Path| {
            let new = Zone::open(built, &|done, total| {
                job.tracker.fraction(done, total);
                !job.cancel.is_cancelled()
            });
            job.cancel.check()?;
            new.map_err(|e| RustyRarError::Other(t!("O FastFile novo não passou na conferência. O original não foi mudado. {e}", "The new FastFile did not pass the check. The original was not changed. {e}")))
        };
        // Os sons não passam pelo Linker: sozinhos, eles são trocados direto no FF original.
        let (mut built, mut new) = (self.path.clone(), None);
        while !pieces.is_empty() || !leaving.is_empty() {
            built = self.link(job, &zone, &stem, &pieces, &leaving, &cited, work.path(), None)?;
            job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
            ff::fix_rebuilt(&self.path, &built)?;
            job.tracker.stage(0.6, 0.75);
            let made = open(&built)?;
            // O Linker traz de volta, inteiro, o que faltou citar.
            let whole: HashSet<(&str, &str)> = made.assets.iter().filter(|a| !a.reference).map(|a| (a.kind, a.name.as_str())).collect();
            let back: Vec<usize> = leaving.iter().copied().filter(|&i| whole.contains(&(zone.assets[i].kind, zone.assets[i].name.as_str()))).collect();
            if back.is_empty() {
                new = Some(made);
                break;
            }
            if pass == 3 {
                return refuse(t!("{} não pode sair do pacote, porque outros itens dependem dele.", "{} cannot leave the package, because other items depend on it.", self.items[back[0]].display));
            }
            // Citar só o que os itens que ficam usam: o resto veio de carona com um que também sai.
            let direct = if pass == 0 { users(&zone, &leaving) } else { HashSet::new() };
            pass += 1;
            let some = back.iter().any(|i| direct.contains(i));
            cited.extend(back.into_iter().filter(|i| !some || direct.contains(i)));
        }
        if !voices.is_empty() {
            built = self.voiced(job, &built, &voices, work.path())?;
            new = None;
        }
        let new = match new {
            Some(new) => new,
            None => open(&built)?,
        };
        self.compare(job, &zone, &new, &pieces, &voices, &leaving, &menu_text.to_lowercase(), &local_text)?;
        report.removed = leaving.len() as u64;
        if !cited.is_empty() {
            let mut names: Vec<&str> = cited.iter().map(|&i| self.items[i].display.as_str()).collect();
            names.sort_unstable();
            let more = if names.len() > 3 { "…" } else { "" };
            report.note(t!(
                "Outros itens deste .ff ainda usam {}{more}. O conteúdo saiu e o nome ficou como referência: o jogo procura em outro pacote e, se não achar, usa um padrão.",
                "Other items in this .ff still use {}{more}. The content is gone and the name stays as a reference: the game looks for it in another package and falls back to a default.",
                names[..names.len().min(3)].join(", ")
            ));
        }
        drop(new);

        job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
        fs::copy(&built, job.out)?;
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }

    /// Muda o nome de itens direto na zona, sem o Linker. `shown` são os caminhos da lista, na ordem de `items`.
    pub(in crate::formats) fn rename(&self, job: &Job, shown: &[&str], pairs: &[(String, String)]) -> Result<Report, RustyRarError> {
        let mut report = Report::default();
        let items: Vec<(&str, &str, &str, bool)> = self.items.iter().zip(shown).map(|(i, s)| (i.kind.as_str(), i.name.as_str(), *s, i.reference)).collect();
        if let Some(i) = self.items.iter().zip(shown).find(|(i, s)| i.sound.is_some() && pairs.iter().any(|p| p.0 == **s)) {
            return other(t!("{} fica dentro do banco de sons deste .ff, que procura o som por este nome.", "{} is stored inside the sound bank of this .ff, which looks for the sound by this name.", i.0.display));
        }
        let names = crate::rename::zone_names(&items, pairs)?;
        let taken = |n: &codrar_formats::zone::NewName| self.items.iter().enumerate().any(|(i, x)| i != n.index && x.kind == self.items[n.index].kind && x.name.eq_ignore_ascii_case(&n.name) && !names.iter().any(|m| m.index == i));
        if let Some(n) = names.iter().find(|n| taken(n)) {
            return other(t!("Já existe um item com este nome: {}.", "There is already an item with this name: {}.", n.name));
        }
        job.tracker.stage(0.0, 0.3);
        let step = |done, total| {
            job.tracker.fraction(done, total);
            !job.cancel.is_cancelled()
        };
        let data = ff::inflate(&self.path, &step)?;
        job.tracker.set_current_file(tr("Mudando os nomes", "Changing the names"));
        let data = Zone::rename(self.game, &data, &names)?;
        job.cancel.check()?;
        self.save(job, data, &mut report)?;
        if names.iter().any(|n| self.items[n.index].kind == "image") {
            report.note(tr(
                "Os pixels da imagem ficam em outro pacote, com o nome dela. Mude o nome também no .ipak ou no .iwd, ou o jogo não acha a imagem.",
                "The pixels of the image are in another package, under its name. Rename it in the .ipak or .iwd as well, or the game will not find the image.",
            ));
        }
        report.note(tr(
            "Os itens deste .ff que usam o que mudou de nome já acompanham. Scripts, outros .ff e o resto do jogo continuam procurando pelo nome antigo.",
            "The items in this .ff that use what was renamed already follow. Scripts, other .ff files and the rest of the game keep looking for the old name.",
        ));
        Ok(report)
    }

    /// Grava em `job.out` uma zona mudada aqui, depois de confirmar que ela abre com o mesmo conteúdo.
    fn save(&self, job: &Job, mut data: Vec<u8>, report: &mut Report) -> Result<(), RustyRarError> {
        job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
        job.tracker.stage(0.4, 1.0);
        let stem = file_stem(job.path);
        if self.game == ff::Game::BlackOps2 {
            data = crate::rename::own_name(data, &self.path, &stem)?;
        }
        let total = data.len() as u64;
        ff::write(self.game, &stem, &data, job.out, &|done| {
            job.tracker.fraction(done, total);
            !job.cancel.is_cancelled()
        })
        .map_err(|e| if job.cancel.is_cancelled() { RustyRarError::Cancelled } else { e.into() })?;
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(())
    }

    /// Imagem no formato do jogo. O FF só guarda o nome e o tamanho dela, então pode não haver o que mudar.
    fn picture(&self, job: &Job, zone: &Zone, file: &str, piece: &Piece, data: &[u8], report: &mut Report) -> Result<Option<Vec<u8>>, RustyRarError> {
        let old = piece.old.filter(|&i| !self.items[i].reference);
        if piece.name.starts_with('*') {
            if !data.starts_with(b"DDS ") {
                return other(t!("{file}: os pixels desta imagem ficam dentro do FastFile. Insira um .dds no lugar dela.", "{file}: the pixels of this image are inside the FastFile. Insert a .dds in its place."));
            }
            return Ok(Some(data.to_vec()));
        }
        if old.is_some_and(|i| zone.dds(i).is_some()) {
            return other(t!("{file}: os pixels desta imagem ficam dentro do FastFile e não podem ser trocados.", "{file}: the pixels of this image are inside the FastFile and cannot be replaced."));
        }
        let version = match self.game {
            ff::Game::WorldAtWar => 6,
            ff::Game::BlackOps => 13,
            ff::Game::BlackOps2 => 27,
        };
        let like = self.external_image(&piece.name)?;
        let iwi = to_iwi(file, data, version, like.as_deref())?;
        job.cancel.check()?;
        if self.game == ff::Game::BlackOps2 {
            report.note(tr(
                "Um .ff só guarda o nome, o tamanho e o código das imagens. Insira o mesmo arquivo também no .ipak que o jogo ou o mod carrega, que é onde ficam os pixels.",
                "A .ff only stores the name, size and code of each image. Insert the same file into the .ipak that the game or mod loads as well, which is where the pixels are.",
            ));
            return Ok(Some(iwi));
        }
        report.note(tr(
            "Um .ff só guarda o nome e o tamanho das imagens. Insira o mesmo arquivo também no .iwd do jogo ou do mod, na pasta images, que é onde ficam os pixels.",
            "A .ff only stores the name and size of each image. Insert the same file into the .iwd of the game or mod as well, in the images folder, which is where the pixels are.",
        ));
        let size = |at: usize| u64::from(u16::from_le_bytes([iwi[at], iwi[at + 1]]));
        let same = old.and_then(|i| serde_json::from_str::<serde_json::Value>(&zone.json(i)).ok()).is_some_and(|v| v["width"] == size(6) && v["height"] == size(8));
        if same {
            report.note(t!("{file} tem o tamanho da imagem original, então não havia nada para mudar no .ff.", "{file} has the size of the original image, so there was nothing to change in the .ff."));
        }
        Ok((!same).then_some(iwi))
    }

    /// Menus que o arquivo chama com `loadMenu`: o Linker precisa de todos. Os que a pessoa também escolheu já estão prontos.
    fn linked_menus(&self, target: &Target, ready: &[Piece], main: &Path, text: &str, all: &mut String) -> Result<(), RustyRarError> {
        let mut todo: Vec<String> = loaded_menus(text);
        let mut seen: HashSet<String> = ready.iter().filter(|p| p.kind == "menulist").map(|p| p.name.to_lowercase()).collect();
        while let Some(rel) = todo.pop() {
            if !seen.insert(rel.to_lowercase()) || !target.part(main, &rel, "menulist")? && !target.part(main, &rel, "menu")? {
                continue;
            }
            let more = String::from_utf8_lossy(&fs::read(target.raw.join(&rel))?).into_owned();
            todo.extend(loaded_menus(&more));
            all.push_str(&more);
        }
        Ok(())
    }

    /// Roda o Linker e devolve o FF novo, ainda na pasta temporária. Com `donor`, os itens novos saem desse outro FF.
    #[allow(clippy::too_many_arguments)]
    fn link(&self, job: &Job, zone: &Zone, stem: &str, pieces: &[Piece], leaving: &HashSet<usize>, cited: &HashSet<usize>, work: &Path, donor: Option<Donor>) -> Result<PathBuf, RustyRarError> {
        let refuse = |m: String| Err(RustyRarError::Other(m));
        let mut lines = vec![format!(">game,{}", match self.game {
            ff::Game::WorldAtWar => "T4",
            ff::Game::BlackOps => "T5",
            ff::Game::BlackOps2 => "T6",
        })];
        let named = self.named()?;
        let created = file_stem(&named);
        // Textos e menus entram antes, para valerem no lugar dos que já existem.
        let early = |p: &&Piece| matches!(p.kind.as_str(), "localize" | "menulist");
        let line = |kind: &str, name: &str| format!("{kind},{}", quote(name));
        lines.extend(cited.iter().map(|&i| &zone.assets[i]).map(|a| format!("{},,{}", a.kind, quote(&a.name))));
        lines.extend(pieces.iter().filter(early).map(|p| line(&p.kind, &p.name)));
        let placed: HashSet<usize> = pieces.iter().filter(early).filter_map(|p| p.old).collect();
        let renewed: HashSet<usize> = pieces.iter().filter_map(|p| p.old).collect();
        let doubled = doubled(zone);
        for (i, a) in zone.assets.iter().enumerate() {
            if placed.contains(&i) || leaving.contains(&i) || doubled.contains(&i) {
                continue;
            }
            if a.kind == "keyvaluepairs" && a.name == created {
                // O Linker refaz esta tabela a partir de linhas próprias.
                let v: serde_json::Value = serde_json::from_str(&zone.json(i)).unwrap_or_default();
                for pair in v["keyValuePairs"].as_array().into_iter().flatten() {
                    lines.push(format!(">level.@{:08x},{}", pair["keyHash"].as_u64().unwrap_or(0), pair["value"].as_str().unwrap_or_default()));
                }
                continue;
            }
            if a.reference && !renewed.contains(&i) { lines.push(format!("{},,{}", a.kind, quote(&a.name))) } else { lines.push(line(a.kind, &a.name)) }
        }
        lines.extend(donor.iter().filter(|d| d.aside).flat_map(|d| d.lines).cloned());
        lines.extend(pieces.iter().filter(|p| p.old.is_none() && !early(p)).map(|p| line(&p.kind, &p.name)));
        lines.extend(donor.iter().filter(|d| !d.aside).flat_map(|d| d.lines).cloned());
        // Os nomes voltam para os bytes originais da zona, que não são UTF-8.
        let text: Vec<u8> = (lines.join("\n") + "\n").chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
        fs::create_dir_all(work.join("zone_source"))?;
        fs::write(work.join("zone_source").join(format!("{stem}.zone")), text)?;

        if pieces.iter().any(|p| p.kind == "xmodel") && donor.as_ref().is_none_or(|d| d.aside) {
            let old: Vec<usize> = pieces.iter().filter(|p| p.kind == "xmodel").filter_map(|p| p.old).filter(|&i| !zone.assets[i].reference).collect();
            let table = hits::table(zone, &old);
            fs::create_dir_all(work.join("raw"))?;
            for file in ["partclassification.csv", "partclassification_mp.csv"] {
                fs::write(work.join("raw").join(file), &table)?;
            }
        }

        tools::unpack(self.tmp.path(), &LINKER)?;
        let mut cmd = Command::new(self.tmp.path().join("Linker.exe"));
        // Um banco de sons só é gravado numa pasta que já existe, com o caminho inteiro.
        let out = work.join("out");
        fs::create_dir_all(&out)?;
        cmd.args(["--no-color", "-v", "-b", ".", "--asset-search-path", "raw", "--source-search-path", "zone_source", "--menu-permissive", "--menu-no-optimization", "--output-folder"]).arg(&out);
        // O Linker fica com o primeiro que tiver o item.
        let mut order: Vec<&Path> = donor.iter().map(|d| d.ff).collect();
        order.insert(usize::from(donor.as_ref().is_some_and(|d| d.first)), &named);
        order.extend(donor.iter().flat_map(|d| d.more).map(PathBuf::as_path));
        order.iter().for_each(|ff| {
            cmd.arg("-l").arg(ff);
        });
        cmd.arg(stem);
        job.tracker.set_current_file(tr("Montando o FastFile", "Building the FastFile"));
        job.tracker.stage(0.05, 0.6);
        let (loaded, total) = (AtomicU64::new(0), lines.len() as u64 * 5 / 4);
        let (status, log) = tools::watch(&mut cmd, work, None, job.cancel, &|l| {
            if l.starts_with("Loaded ") {
                job.tracker.fraction((loaded.fetch_add(1, Relaxed) + 1).min(total), total);
            }
        })
        .map_err(|e| match e {
            RustyRarError::Io(e) => RustyRarError::Other(t!("O Linker não iniciou: {e}", "The Linker did not start: {e}")),
            e => e,
        })?;
        let built = out.join(format!("{stem}.ff"));
        if !status.success() || !built.is_file() {
            if self.unsign(&log)? {
                return self.link(job, zone, stem, pieces, leaving, cited, work, donor);
            }
            let mut why: Vec<&str> = log.lines().filter(|l| l.to_lowercase().contains("error")).filter(|l| !l.starts_with("Loaded ") && !l.starts_with("Successfully ")).take(3).collect();
            if why.is_empty() {
                why.extend(log.lines().last());
            }
            return refuse(t!("O FastFile não pôde ser montado com estes arquivos. O original não foi mudado.\n{}", "The FastFile could not be built with these files. The original was not changed.\n{}", why.join("\n")));
        }
        let source = donor.filter(|d| !d.aside).map_or("disk".to_owned(), |d| file_stem(d.ff));
        for p in pieces {
            if !log.lines().any(|l| l.starts_with(&format!("Loaded {} \"{}\" (src: {source})", p.kind, p.name))) {
                return refuse(t!("O Linker não usou o arquivo de {}. O original não foi mudado.", "The Linker did not use the file for {}. The original was not changed.", p.name));
            }
        }
        Ok(built)
    }

    /// Troca os sons guardados em `from` e devolve o FF novo, ainda na pasta temporária.
    fn voiced(&self, job: &Job, from: &Path, voices: &[Voice], work: &Path) -> Result<PathBuf, RustyRarError> {
        job.tracker.set_current_file(tr("Trocando os sons", "Replacing the sounds"));
        job.tracker.stage(0.4, 0.6);
        let to = work.join("sons.ff");
        let name = |v: &Voice| self.items[v.old].name.as_str();
        let find = |places: &[ff::Place], zone: &[u8]| {
            let mut out = Vec::new();
            for v in voices {
                // O mesmo som pode estar em mais de um banco do FF.
                let same: Vec<usize> = (0..places.len()).filter(|&i| places[i].name.replace('\\', "/") == name(v).replace('\\', "/")).collect();
                if same.is_empty() {
                    return Err(codrar_formats::Error::Invalid(t!("{} não foi encontrado dentro do .ff", "{} was not found inside the .ff", name(v))));
                }
                for i in same {
                    let shape = places[i].shape(self.game, zone).unwrap_or(sound::Shape::new(&v.pcm, 48000));
                    out.push((i, sound::Coded::new(v.pcm.clone(), shape)?));
                }
            }
            Ok(out)
        };
        let done = ff::replace_sounds(from, &to, &find, &|done, total| {
            job.tracker.fraction(done, total);
            !job.cancel.is_cancelled()
        });
        job.cancel.check()?;
        done?;
        // Os outros sons precisam continuar iguais, byte por byte.
        job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
        let read = |p: &Path| ff::inflate(p, &|_, _| !job.cancel.is_cancelled());
        let (a, b) = rayon::join(|| read(from), || read(&to));
        job.cancel.check()?;
        let (a, b) = (a?, b?);
        let (old, new) = (ff::places(self.game, &a), ff::places(self.game, &b));
        let changed = |n: &str| voices.iter().any(|v| name(v).replace('\\', "/") == n.replace('\\', "/"));
        if old.len() != new.len() || old.iter().zip(&new).any(|(x, y)| x.name != y.name || !changed(&x.name) && x.data(&a) != y.data(&b)) {
            return other(tr("Os sons do FastFile novo não passaram na conferência. O original não foi mudado.", "The sounds of the new FastFile did not pass the check. The original was not changed."));
        }
        Ok(to)
    }

    /// Todo item que não foi inserido precisa continuar no FF novo, com o mesmo conteúdo.
    #[allow(clippy::too_many_arguments)]
    fn compare(&self, job: &Job, old: &Zone, new: &Zone, pieces: &[Piece], voices: &[Voice], leaving: &HashSet<usize>, menus: &str, texts: &str) -> Result<(), RustyRarError> {
        let mut index: HashMap<(&str, bool, &str), Vec<usize>> = HashMap::new();
        for (j, a) in new.assets.iter().enumerate() {
            index.entry((a.kind, a.reference, a.name.as_str())).or_default().push(j);
        }
        for p in pieces.iter().filter(|p| p.kind != "localize") {
            if !index.contains_key(&(p.kind.as_str(), false, p.name.as_str())) {
                return other(t!("{} não entrou no FastFile novo. O original não foi mudado.", "{} is not in the new FastFile. The original was not changed.", p.name));
            }
        }
        let changed: HashSet<usize> = pieces.iter().filter_map(|p| p.old).chain(voices.iter().map(|v| v.old)).collect();
        // No BO1 os sons ficam dentro dos bancos, que só podem mudar neles.
        let sounds: HashSet<&str> = voices.iter().map(|v| self.items[v.old].name.as_str()).collect();
        let texts: HashSet<&str> = references(texts).collect();
        // Itens que mudam junto com o que foi inserido.
        let has = |kinds: &[&str]| pieces.iter().any(|p| kinds.contains(&p.kind.as_str()));
        let weapons = has(&["weapon", "attachment", "attachmentunique"]);
        let follows = |kind: &str, name: &str| match kind {
            "menu" => !menus.is_empty() && menus.contains(&name.to_lowercase()),
            "localize" => texts.contains(name),
            "attachmentunique" => weapons,
            _ => false,
        };
        let mut seen: HashMap<(&str, bool, &str), usize> = HashMap::new();
        let mut pairs = Vec::new();
        let doubled = doubled(old);
        let (created, stem) = (file_stem(&self.named()?), file_stem(job.path));
        for (i, a) in old.assets.iter().enumerate() {
            // Esta tabela tem sempre o nome do FF, que pode ter sido renomeado.
            let name = if a.kind == "keyvaluepairs" && a.name == created { &stem } else { &a.name };
            let id = (a.kind, a.reference, name.as_str());
            let n = seen.entry(id).or_default();
            let j = index.get(&id).and_then(|l| l.get(*n)).copied();
            *n += 1;
            // De uma referência só o nome vale: o resto dos campos é lixo que ninguém lê.
            if a.reference && j.is_some() {
                continue;
            }
            if !changed.contains(&i) && !leaving.contains(&i) && !doubled.contains(&i) && !(follows(a.kind, &a.name) && index.contains_key(&(a.kind, false, a.name.as_str()))) {
                pairs.push((i, j));
            }
        }
        job.tracker.stage(0.75, 0.95);
        let done = AtomicU64::new(0);
        let differs = |&(i, j): &(usize, Option<usize>)| {
            let bad = !job.cancel.is_cancelled() && j.is_none_or(|j| !old.same(i, new, j, &sounds));
            job.tracker.fraction(done.fetch_add(1, Relaxed) + 1, pairs.len() as u64);
            bad.then(|| format!("{}/{}", old.assets[i].kind, old.assets[i].name))
        };
        // Um mapa inteiro em texto ocupa muita memória: esses vão um de cada vez.
        let (big, small): (Vec<_>, Vec<_>) = pairs.iter().partition(|p| old.assets[p.0].kind.contains("world") || old.assets[p.0].kind.starts_with("clipmap"));
        let mut wrong: Vec<String> = big.into_iter().filter_map(differs).collect();
        wrong.extend(small.into_par_iter().filter_map(differs).collect::<Vec<_>>());
        job.cancel.check()?;
        if !wrong.is_empty() {
            let some = wrong.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
            return other(t!(
                "A inserção mudaria {} itens que não foram escolhidos ({some}). O original não foi mudado.",
                "The insertion would change {} items that were not chosen ({some}). The original was not changed.",
                wrong.len()
            ));
        }
        Ok(())
    }
}

/// Texto de tradução completo a partir de um arquivo inteiro ou de um trecho dele.
fn translation(data: &[u8]) -> Option<String> {
    let mut text = String::from_utf8(data.to_vec()).unwrap_or_else(|_| data.iter().map(|&b| char::from(b)).collect());
    text = text.trim_start_matches('\u{feff}').to_owned();
    references(&text).next()?;
    if !text.contains("LANG_ENGLISH") {
        // O Linker só lê esta língua, e a zona não guarda de qual língua o texto é.
        let other = text.lines().find_map(|l| l.split_whitespace().next().filter(|w| w.starts_with("LANG_")))?.to_owned();
        text = text.replace(&other, "LANG_ENGLISH");
    }
    if !text.lines().any(|l| l.starts_with("VERSION")) {
        text = format!("VERSION \"1\"\nCONFIG \"\"\nFILENOTES \"\"\n\n{text}");
    }
    if !text.lines().any(|l| l.trim() == "ENDMARKER") {
        text = format!("{}\n\nENDMARKER\n", text.trim_end());
    }
    Some(text)
}

/// Referências a itens que a própria zona também tem inteiros. Alguns mods têm as duas coisas, e o Linker ficaria só com a referência.
fn doubled(zone: &Zone) -> HashSet<usize> {
    let whole: HashSet<(&str, &str)> = zone.assets.iter().filter(|a| !a.reference).map(|a| (a.kind, a.name.as_str())).collect();
    (0..zone.assets.len()).filter(|&i| zone.assets[i].reference && whole.contains(&(zone.assets[i].kind, zone.assets[i].name.as_str()))).collect()
}

/// Quais dos itens que saem ainda são citados pelos que ficam.
fn users(zone: &Zone, leaving: &HashSet<usize>) -> HashSet<usize> {
    let mut names: HashMap<String, Vec<usize>> = HashMap::new();
    for &i in leaving {
        let quoted = serde_json::Value::from(zone.assets[i].name.as_str()).to_string();
        names.entry(quoted[1..quoted.len() - 1].to_owned()).or_default().push(i);
    }
    if names.is_empty() {
        return HashSet::new();
    }
    let staying = (0..zone.assets.len()).into_par_iter().filter(|i| !leaving.contains(i) && !zone.assets[*i].reference);
    staying
        .flat_map_iter(|i| {
            let text = zone.json(i);
            let own = zone.assets[i].name.as_str();
            text.split('"').filter(|s| *s != own).filter_map(|s| names.get(s.trim_start_matches(','))).flatten().copied().collect::<HashSet<_>>()
        })
        .collect()
}

fn file_stem(path: &Path) -> String {
    ff::stem(path)
}

/// O jogo guarda os textos com um byte por letra (Windows-1252). As letras que `translation` leu byte a byte voltam ao que eram.
fn one_byte(c: char) -> u8 {
    codrar_formats::text::byte(c).or_else(|| u8::try_from(u32::from(c)).ok()).unwrap_or(b'?')
}

fn references(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter_map(|l| Some(l.strip_prefix("REFERENCE")?.trim().trim_matches('"')))
}

/// Um arquivo de textos só com os códigos escolhidos.
pub(super) fn only(data: &[u8], keep: &HashSet<&str>) -> Vec<u8> {
    let text: String = data.iter().map(|&b| char::from(b)).collect();
    without(&text, &|code| !keep.contains(code)).chars().map(|c| c as u8).collect()
}

/// O texto de tradução sem os códigos que `drop` reconhece.
fn without(text: &str, drop: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut keep = true;
    for l in text.lines() {
        if let Some(code) = references(l).next() {
            keep = !drop(code);
        } else if l.trim() == "ENDMARKER" {
            keep = true;
        }
        if keep {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// Arquivo que só existe como parte de um modelo ou de uma arma.
fn is_part(i: &InputItem) -> bool {
    let path = i.disk_path.to_string_lossy().replace('\\', "/").to_lowercase();
    let folder = path.rsplit_once('/').map_or("", |x| x.0);
    MESHES.contains(&extension(&i.archive_path).as_str()) || folder.split('/').any(|c| PARTS.contains(&c))
}

/// Malhas de cada nível de detalhe do modelo.
fn meshes(json: &[u8]) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_slice(json.strip_prefix(b"\xef\xbb\xbf").unwrap_or(json)).unwrap_or_default();
    v["lods"].as_array().into_iter().flatten().filter_map(|l| Some(l["file"].as_str()?.to_owned())).collect()
}

/// Gráficos de precisão e tabelas de chama que a arma cita, em pares `chave\valor`.
fn weapon_parts(text: &str) -> Vec<String> {
    let parts: Vec<&str> = text.trim().split('\\').collect();
    let value = |key: &str| parts.iter().position(|p| p.eq_ignore_ascii_case(key)).and_then(|i| parts.get(i + 1)).filter(|v| !v.is_empty());
    let mut out = Vec::new();
    for (key, folder) in [("aiVsAiAccuracyGraph", "accuracy/aivsai"), ("aiVsPlayerAccuracyGraph", "accuracy/aivsplayer"), ("flameTableFirstPerson", "weapons"), ("flameTableThirdPerson", "weapons")] {
        out.extend(value(key).map(|v| format!("{folder}/{v}")));
    }
    out
}

fn loaded_menus(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.trim_start().to_lowercase().starts_with("loadmenu"))
        .filter_map(|l| Some(l.split('"').nth(1)?.replace('\\', "/")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconhece_textos_em_pares() {
        assert!(is_info(b"WEAPONFILE\\displayName\\Arma") && is_info(b"ATTACHMENTFILE\\x\\1\n"));
        assert!(!is_info(b"{ \"a\": 1 }") && !is_info(b"REFERENCE  A") && !is_info(b"\\a\\b") && !is_info(b""));
    }
}
