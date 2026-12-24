//! Uma zona pequena com sons novos do WaW ou do BO1. O Linker não sabe criar esse tipo de item, mas copia de outro FF.
use super::*;

/// Como um som toca.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Play {
    /// Sai de um lugar do mapa e some com a distância. Senão, toca igual para o jogador, como uma música.
    pub placed: bool,
    pub looping: bool,
    /// De 0 a 1.
    pub volume: f32,
    /// Até esta distância o som é ouvido no volume cheio.
    pub near: f32,
    /// A partir daqui ele não é mais ouvido.
    pub far: f32,
}

/// Um som que toca um arquivo da pasta `sound` de um .iwd. Mais de um com o mesmo nome são variações, que o jogo sorteia.
#[derive(Debug, Clone, PartialEq)]
pub struct Alias {
    pub name: String,
    /// O caminho a partir da pasta `sound`, com a extensão.
    pub file: String,
    /// Os campos como na zona, com os ponteiros vazios.
    fields: Vec<u8>,
}

/// O volume e a frequência do BO1, em 16 bits.
fn part(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0) as u16
}

impl Alias {
    pub fn new(game: Game, name: &str, file: &str, play: &Play) -> Result<Self> {
        let (near, far) = if play.placed { (play.near, play.far.max(play.near + 1.0)) } else { (120.0, 600.0) };
        let id = names::code(name);
        let fields = match game {
            Game::WorldAtWar => {
                let (one, half) = (1f32.to_bits(), 0.5f32.to_bits());
                let volume = play.volume.clamp(0.0, 1.0).to_bits();
                // Falloff, alto-falantes e canal são os das vozes dos mapas de zumbi.
                let (curve, speakers) = if play.placed { (5, 5) } else { (8, 14) };
                let flags = 0x00c0_4100 | u32::from(play.placed) << 6 | u32::from(play.looping);
                let mut f = [0u32; 46];
                f[1] = id;
                f[7..15].copy_from_slice(&[volume, volume, one, one, near.to_bits(), far.to_bits(), far.to_bits(), one]);
                f[15] = one;
                f[21..31].copy_from_slice(&[40f32.to_bits(), 60f32.to_bits(), 0.25f32.to_bits(), one, half, one, one, 0, half, 0]);
                f[32..38].copy_from_slice(&[speakers, flags, curve, curve, 9, 9]);
                f[45] = one;
                f.iter().flat_map(|v| v.to_le_bytes()).collect()
            }
            Game::BlackOps => {
                let volume = part(play.volume);
                // Os das músicas das máquinas de perk, ou os de um aviso que toca igual em todo lugar.
                let flags = 0x160e_8088 | u32::from(play.placed) << 1 | u32::from(play.looping);
                let (near, far) = if play.placed { (near.min(65534.0) as u16, far.min(65535.0) as u16) } else { (0, 0) };
                let mut f = vec![0; 84];
                f[4..8].copy_from_slice(&id.to_le_bytes());
                f[20..24].copy_from_slice(&flags.to_le_bytes());
                let reverb = if play.placed { 46395 } else { 0 };
                let words = [1000, 0, reverb, 0, volume, volume, 65535, 32767, 32767, 32767, near, far, far, 0, 0, 0];
                words.iter().enumerate().for_each(|(i, w): (usize, &u16)| f[36 + i * 2..][..2].copy_from_slice(&w.to_le_bytes()));
                let (dry, wet) = if play.placed { (20, 19) } else { (0, 0) };
                f[68..83].copy_from_slice(&[63, 255, 255, 0, 127, 90, 90, 0, dry, wet, 15, 2, 5, 5, 27]);
                f
            }
            Game::BlackOps2 => return bad(tr("No Black Ops II, quem cria o banco de sons é o Linker", "In Black Ops II, the Linker creates the sound bank")),
        };
        Ok(Self { name: name.to_owned(), file: file.to_owned(), fields })
    }

    /// Os sons de um banco do BO1 que só tem sons criados aqui. Nada se um deles é de outro tipo.
    pub fn of_bank(map: &Map, data: &[u8], asset: usize) -> Option<Vec<Self>> {
        let root = map.root(asset);
        let count = |path: &str| map.go(root, path).map_or(0, |s| map.number(s));
        let mut out = Vec::new();
        for i in 0..count("aliasCount") {
            for j in 0..count(&format!("alias[{i}].count")) {
                let at = map.go(root, &format!("alias[{i}].head[{j}]"))?;
                let mut fields = map.bytes(data, at, 84)?.to_vec();
                let text = |path: &str| map.go(at, path).map(|s| map.text(s)).unwrap_or_default();
                let file = text("soundFile.u.streamSnd.filename").replace('\\', "/");
                if map.go(at, "soundFile.type").is_none_or(|s| map.number(s) != 2) || file.is_empty() || !text("subtitle").is_empty() || !text("secondaryname").is_empty() {
                    return None;
                }
                fields[..4].fill(0);
                fields[8..20].fill(0);
                out.push(Self { name: text("name"), file: file.strip_prefix("sound/").unwrap_or(&file).to_owned(), fields });
            }
        }
        (count("radverbCount") == 0 && count("snapshotCount") == 0).then_some(out)
    }
}

/// Um som da lista de um FF: o nome que os scripts usam, o arquivo que toca e como ele toca.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    /// O recurso, a posição na lista dele e a variação.
    pub at: [usize; 3],
    pub bank: String,
    pub name: String,
    pub file: String,
    /// O código do arquivo nos .sabs e .sabl do BO2.
    pub id: u32,
    pub streamed: bool,
    pub placed: bool,
    pub looping: bool,
    /// O jogo sorteia um volume entre estes dois, de 0 a 1.
    pub volume: [f32; 2],
    pub near: f32,
    pub far: f32,
}

/// O que muda num som da lista.
#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    pub at: [usize; 3],
    /// Para ter certeza de que é o mesmo som.
    pub name: String,
    pub volume: Option<[f32; 2]>,
    pub distance: Option<[f32; 2]>,
    pub looping: Option<bool>,
}

impl Map {
    /// O lugar de um som da lista.
    fn alias(&self, [asset, list, variant]: [usize; 3]) -> Option<Spot> {
        self.zone.assets.get(asset)?;
        let path = if self.zone.game == Game::WorldAtWar { format!("head[{variant}]") } else { format!("alias[{list}].head[{variant}]") };
        self.go(self.root(asset), &path)
    }

    /// Os sons citados na zona, na ordem dela.
    pub fn sounds(&self) -> Vec<Sound> {
        let waw = self.zone.game == Game::WorldAtWar;
        let mut out = Vec::new();
        for (i, a) in self.zone.assets.iter().enumerate().filter(|(_, a)| !a.reference && a.kind == if waw { "sound" } else { "soundbank" }) {
            let count = |path: &str| self.go(self.root(i), path).map_or(0, |s| self.number(s)) as usize;
            let lists = if waw { 1 } else { count("aliasCount") };
            for list in 0..lists {
                let variants = if waw { count("count") } else { count(&format!("alias[{list}].count")) };
                out.extend((0..variants).filter_map(|v| self.sound([i, list, v], if waw { "" } else { &a.name })));
            }
        }
        out
    }

    fn sound(&self, at: [usize; 3], bank: &str) -> Option<Sound> {
        let root = self.alias(at)?;
        let game = self.zone.game;
        let number = |path: &str| self.go(root, path).map_or(0, |s| self.number(s));
        let text = |path: &str| self.go(root, path).map(|s| self.text(s)).unwrap_or_default();
        let waw = game == Game::WorldAtWar;
        let value = |path: &str| if waw { self.go(root, path).map_or(0.0, |s| self.float(s)) } else { number(path) as u16 as f32 };
        let volume = |path: &str| if waw { value(path) } else { value(path) / 65535.0 };
        let (file, id, streamed, looping, placed) = if game == Game::BlackOps2 {
            (text("assetFileName"), number("assetId") as u32, number("flags.loadType") != 1, number("flags.looping") != 0, number("flags.panType") != 0)
        } else {
            let (kind, flags) = (number("soundFile.type"), number("flags"));
            let file = match kind {
                1 => text("soundFile.u.loadSnd.name"),
                _ if waw => format!("{}/{}", text("soundFile.u.streamSnd.filename.dir"), text("soundFile.u.streamSnd.filename.name")),
                _ => text("soundFile.u.streamSnd.filename"),
            };
            (file, 0, kind != 1, flags & 1 != 0, flags >> if waw { 6 } else { 1 } & 1 != 0)
        };
        let file = file.replace('\\', "/").trim_start_matches('/').to_owned();
        let name = text(if waw { "aliasName" } else { "name" });
        Some(Sound { at, bank: bank.to_owned(), name, file, id, streamed, placed, looping, volume: [volume("volMin"), volume("volMax")], near: value("distMin"), far: value("distMax") })
    }

    /// Muda um som da lista em `data`, que é o arquivo descompactado de onde a zona saiu.
    pub fn tune(&self, data: &mut [u8], t: &Tune) -> Result<()> {
        let gone = || Error::Invalid(t!("O som {} não está mais neste lugar da lista", "The sound {} is no longer in this place of the list", t.name));
        let root = self.alias(t.at).ok_or_else(gone)?;
        let now = self.sound(t.at, "").filter(|s| s.name == t.name).ok_or_else(gone)?;
        let game = self.zone.game;
        let mut set = |path: &str, v: f32, scale: f32| -> Result<()> {
            let s = self.go(root, path).ok_or_else(gone)?;
            if game == Game::WorldAtWar { self.set_float(data, s, v) } else { self.set(data, s, (v * scale).round().clamp(0.0, 65535.0) as i64) }
        };
        if let Some([min, max]) = t.volume.map(|v| v.map(|x| x.clamp(0.0, 1.0))) {
            set("volMin", min.min(max), 65535.0)?;
            set("volMax", max.max(min), 65535.0)?;
        }
        if let Some([near, far]) = t.distance {
            ensure(near >= 0.0 && far >= near && (game == Game::WorldAtWar || far <= 65535.0), tr("A distância máxima precisa ser maior que a mínima e não passar de 65535", "The maximum distance has to be greater than the minimum and at most 65535"))?;
            // O eco acompanha na mesma proporção.
            let echo = self.go(root, "distReverbMax").map_or(0.0, |s| if game == Game::WorldAtWar { self.float(s) } else { self.number(s) as u16 as f32 });
            set("distMin", near, 1.0)?;
            set("distMax", far, 1.0)?;
            set("distReverbMax", if now.far > 0.0 { echo / now.far * far } else { far }, 1.0)?;
        }
        if let Some(on) = t.looping {
            if game == Game::BlackOps2 {
                self.set(data, self.go(root, "flags.looping").ok_or_else(gone)?, on.into())?;
            } else {
                let bit = |data: &mut [u8], path: &str| -> Result<()> {
                    let s = self.go(root, path).ok_or_else(gone)?;
                    self.set(data, s, self.number(s) & !1 | i64::from(on))
                };
                bit(data, "flags")?;
                // Um som guardado no próprio FF do BO1 leva a mesma marca.
                if game == Game::BlackOps && !now.streamed {
                    bit(data, "soundFile.u.loadSnd.sound.flags")?;
                }
            }
        }
        Ok(())
    }
}

/// O conteúdo de uma zona, na ordem em que o jogo lê.
#[derive(Default)]
struct Body(Vec<u8>);

impl Body {
    fn words(&mut self, v: &[u32]) {
        v.iter().for_each(|w| self.0.extend(w.to_le_bytes()));
    }

    fn text(&mut self, s: &str) {
        self.0.extend(s.chars().map(|c| crate::text::byte(c).unwrap_or(b'?')).chain([0]));
    }

    /// Os campos de um som, com o que cada ponteiro dele traz logo depois.
    fn alias(&mut self, game: Game, a: &Alias) {
        let mut fields = a.fields.clone();
        fields[..4].fill(0xff);
        fields[if game == Game::WorldAtWar { 20..24 } else { 16..20 }].fill(0xff);
        self.0.extend(fields);
    }

    fn after_alias(&mut self, game: Game, a: &Alias) {
        self.text(&a.name);
        let file = a.file.replace('/', "\\");
        if game == Game::WorldAtWar {
            let (dir, name) = file.rsplit_once('\\').unwrap_or(("", &file));
            self.words(&[2 | 1 << 8, names::code(&file), FOLLOW, FOLLOW, 0]);
            self.text(dir);
            self.text(name);
        } else {
            self.words(&[FOLLOW, 2 | 1 << 8, FOLLOW, 0]);
            self.text(&format!("sound\\{file}"));
        }
    }
}

/// O índice de um banco: cada som fica na posição do código dele, ou na vaga mais perto, ligada pela posição certa.
fn index(ids: &[u32]) -> Vec<[u16; 2]> {
    let n = ids.len();
    let mut out: Vec<Option<[u16; 2]>> = vec![None; n];
    let mut late = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        let slot = &mut out[*id as usize % n];
        if slot.is_none() { *slot = Some([i as u16, u16::MAX]) } else { late.push(i) }
    }
    for i in late {
        let mut at = ids[i] as usize % n;
        while let Some([_, next]) = out[at].filter(|s| s[1] != u16::MAX) {
            at = next.into();
        }
        let free = (1..n).flat_map(|d| [(at + d) % n, (at + n - d) % n]).find(|&f| out[f].is_none()).unwrap_or(at);
        out[free] = Some([i as u16, u16::MAX]);
        if let Some(s) = &mut out[at] {
            s[1] = free as u16;
        }
    }
    out.into_iter().map(|s| s.unwrap_or([u16::MAX; 2])).collect()
}

/// Uma zona com estes sons: cada um é um item no WaW, e no BO1 todos ficam no banco `bank`.
pub fn voices(game: Game, bank: &str, sounds: &[Alias]) -> Result<Vec<u8>> {
    let mut lists: BTreeMap<String, Vec<&Alias>> = BTreeMap::new();
    sounds.iter().for_each(|a| lists.entry(a.name.to_lowercase()).or_default().push(a));
    ensure(!lists.is_empty() && lists.len() < 0xffff, tr("Banco de som não suportado", "Sound bank is not supported"))?;
    let name = if game == Game::WorldAtWar { "sound" } else { "soundbank" };
    let kind = schema::of(game).kinds.iter().find(|k| k.1.name == name).map(|k| *k.0);
    let Some(kind) = kind.filter(|_| game != Game::BlackOps2) else { return bad(tr("Banco de som não suportado", "Sound bank is not supported")) };
    let mut b = Body::default();
    let count = if game == Game::WorldAtWar { lists.len() } else { 1 } as u32;
    b.words(&[0, 0, count, FOLLOW]);
    (0..count).for_each(|_| b.words(&[kind, FOLLOW]));
    let variants = |b: &mut Body, list: &[&Alias]| {
        list.iter().for_each(|a| b.alias(game, a));
        list.iter().for_each(|a| b.after_alias(game, a));
    };
    if game == Game::WorldAtWar {
        for list in lists.values() {
            b.words(&[FOLLOW, FOLLOW, list.len() as u32]);
            b.text(&list[0].name);
            variants(&mut b, list);
        }
    } else {
        b.words(&[FOLLOW, lists.len() as u32, FOLLOW, FOLLOW, 0, 0, 0, 0, 0, 0]);
        b.text(bank);
        let ids: Vec<u32> = lists.keys().map(|n| names::code(n)).collect();
        lists.values().zip(&ids).for_each(|(l, id)| b.words(&[FOLLOW, *id, FOLLOW, l.len() as u32, 0]));
        for list in lists.values() {
            b.text(&list[0].name);
            variants(&mut b, list);
        }
        index(&ids).iter().for_each(|[v, next]| b.words(&[u32::from(*v) | u32::from(*next) << 16]));
    }
    let blocks = schema::of(game).blocks.len();
    // Cada bloco com folga: o Linker calcula os tamanhos certos quando monta o FF.
    let size = b.0.len() as u32;
    let mut head = Body::default();
    head.words(&[size, 0]);
    head.words(&vec![size * 2 + 0x1000; blocks]);
    Ok([head.0, b.0].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zona_de_sons_e_lida_de_volta() {
        let play = Play { placed: true, looping: true, volume: 0.5, near: 100.0, far: 900.0 };
        for game in [Game::WorldAtWar, Game::BlackOps] {
            let one = |n: &str, f: &str| Alias::new(game, n, f, &play).unwrap();
            let all = [one("meu_som", "codrar/a.wav"), one("outro", "codrar/b.wav"), one("meu_som", "codrar/a2.wav"), one("mais", "c.wav")];
            let data = voices(game, "mod_codrar.all", &all).unwrap();
            let map = Map::open(game, &data).unwrap();
            assert_eq!(map.zone.leftover.last(), Some(&0));
            let json: Vec<serde_json::Value> = (0..map.zone.assets.len()).map(|i| serde_json::from_str(&map.zone.json(i)).unwrap()).collect();
            if game == Game::WorldAtWar {
                assert_eq!(map.zone.assets.iter().map(|a| (a.kind, a.name.as_str())).collect::<Vec<_>>(), [("sound", "mais"), ("sound", "meu_som"), ("sound", "outro")]);
                let head = &json[1]["head"][1];
                assert_eq!(head["soundFile"]["u"]["streamSnd"]["filename"]["name"], "a2.wav");
                assert_eq!((head["volMax"].as_f64(), head["distMax"].as_f64(), head["probability"].as_f64(), head["gap9"].as_u64()), (Some(0.5), Some(900.0), Some(1.0), Some(1065353216)));
            } else {
                assert_eq!(map.zone.assets[0].name, "mod_codrar.all");
                assert_eq!(json[0]["alias"][1]["head"][1]["soundFile"]["u"]["streamSnd"]["filename"], "sound\\codrar\\a2.wav");
                assert_eq!(json[0]["alias"][2]["head"][0]["distMax"], 900);
                let mut back = Alias::of_bank(&map, &data, 0).unwrap();
                back.sort_by(|a, b| a.file.cmp(&b.file));
                let mut want = all.to_vec();
                want.sort_by(|a, b| a.file.cmp(&b.file));
                assert_eq!(back, want);
            }
        }
    }

    #[test]
    fn o_indice_acha_todos() {
        let ids: Vec<u32> = (0..500u32).map(|i| names::code(&format!("som_{}", i * 7919))).collect();
        let table = index(&ids);
        for (i, id) in ids.iter().enumerate() {
            let mut at = *id as usize % ids.len();
            while usize::from(table[at][0]) != i {
                at = table[at][1].into();
            }
        }
    }
}
