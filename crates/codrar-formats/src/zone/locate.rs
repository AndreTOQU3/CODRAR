//! O lugar no arquivo de cada campo de uma zona, para mudar números e nomes sem remontar o resto.
use super::*;

/// Uma zona lida junto com a posição de cada trecho dela no arquivo descompactado.
pub struct Map {
    pub zone: Zone,
    reads: Vec<Vec<(usize, usize)>>,
    /// Os ponteiros que levam a cada texto, na ordem de leitura, e onde a leitura estava em cada um.
    texts: HashMap<u32, Vec<Use>>,
}

/// Um valor da zona. Cada passo de `Map::go` leva a outro.
#[derive(Clone, Copy)]
pub struct Spot {
    addr: u32,
    ty: Ty,
    member: Option<&'static Member>,
    depth: usize,
}

/// Um nome novo para um recurso, e o conteúdo novo dos que guardam o próprio nome dentro dele.
pub struct NewName {
    pub index: usize,
    pub name: String,
}

impl Map {
    pub fn open(game: Game, data: &[u8]) -> Result<Self> {
        let n = schema::of(game).blocks.len();
        let shift = Shift { swaps: vec![], used: 0, pos: vec![0; n], moved: vec![vec![]; n], reads: vec![vec![]; n], links: vec![], texts: HashMap::new(), uses: 0 };
        let (zone, shift, _) = Zone::start(game, data, false, Some(shift), &|_, _| true)?;
        let s = shift.unwrap_or_else(|| unreachable!("a leitura devolve o que recebeu"));
        Ok(Self { zone, reads: s.reads, texts: s.texts })
    }

    fn file(&self, addr: u32) -> Option<usize> {
        let (b, at) = ((addr >> OFF_BITS) as usize, (addr & OFF_MASK) as usize);
        let reads = self.reads.get(b)?;
        let r = reads[..reads.partition_point(|r| r.0 <= at)].last()?;
        Some(r.1 + at - r.0)
    }

    /// O começo de um recurso.
    pub fn root(&self, asset: usize) -> Spot {
        self.zone.root(asset)
    }

    pub fn go(&self, from: Spot, path: &str) -> Option<Spot> {
        self.zone.go(from, path)
    }

    pub fn number(&self, s: Spot) -> i64 {
        self.zone.number(s)
    }

    pub fn float(&self, s: Spot) -> f32 {
        self.zone.float(s)
    }

    pub fn text(&self, s: Spot) -> String {
        self.zone.string(s)
    }

    /// Os bytes de um valor, a partir do começo dele, em `data`, que é o arquivo descompactado.
    pub fn bytes<'a>(&self, data: &'a [u8], s: Spot, len: usize) -> Option<&'a [u8]> {
        data.get(self.file(s.addr)?..)?.get(..len)
    }

    /// Muda um número em `data`, que é o arquivo descompactado de onde a zona saiu.
    pub fn set(&self, data: &mut [u8], s: Spot, value: i64) -> Result<()> {
        let size = size_of_fmt(Zone::fmt(s));
        let lost = || Error::Invalid(tr("Este campo não está no arquivo", "This field is not in the file").into());
        let at = self.file(s.addr).filter(|_| size > 0).ok_or_else(lost)?;
        // Um campo de bits pode terminar antes do tamanho do tipo.
        let size = size.min(data.len().saturating_sub(at));
        let place = &mut data[at..at + size];
        let mut raw = [0; 8];
        raw[..size].copy_from_slice(place);
        let new = match s.member.and_then(|m| m.bits) {
            Some((from, len)) => {
                let mask = ((1u64 << len.min(63)) - 1) << from;
                u64::from_le_bytes(raw) & !mask | (value as u64) << from & mask
            }
            None => value as u64,
        };
        place.copy_from_slice(&new.to_le_bytes()[..size]);
        Ok(())
    }

    pub fn set_float(&self, data: &mut [u8], s: Spot, value: f32) -> Result<()> {
        let at = self.file(s.addr).and_then(|at| data.get_mut(at..at + 4));
        let Some(place) = at else { return bad(tr("Este campo não está no arquivo", "This field is not in the file")) };
        place.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    /// Onde fica o texto do nome de um recurso. Nada se o nome é fixo no jogo.
    fn title(&self, asset: usize) -> Option<Spot> {
        let a = &self.zone.assets[asset];
        let schema = self.zone.mem.schema;
        let kind = schema.kinds.values().find(|k| k.st == a.st && k.name == a.kind).or_else(|| schema.kinds.values().find(|k| k.st == a.st))?;
        if kind.fixed.is_some() || kind.title.is_empty() {
            return None;
        }
        self.go(self.root(asset), &kind.title.join("."))
    }
}

/// Caminhos dentro de um recurso, como `alias[3].head[0].volMin`.
impl Zone {
    /// O começo de um recurso.
    pub fn root(&self, asset: usize) -> Spot {
        let a = &self.assets[asset];
        Spot { addr: a.addr, ty: Ty::Struct(a.st), member: None, depth: 0 }
    }

    fn mods(s: Spot) -> &'static [Mod] {
        s.member.map_or(&[], |m| &m.mods[s.depth..])
    }

    fn step(&self, s: Spot, n: u32) -> Option<Spot> {
        let addr = match Self::mods(s).first()? {
            Mod::Ptr { size, .. } => self.mem.u32(s.addr).ok().filter(|&v| v != 0)? - 1 + n * size,
            Mod::Arr { size, .. } => s.addr + n * size,
        };
        Some(Spot { addr, depth: s.depth + 1, ..s })
    }

    fn named(&self, st: usize, addr: u32, name: &str) -> Option<Spot> {
        self.mem.schema.structs[st].members.iter().find_map(|m| {
            if m.name == name {
                return Some(Spot { addr: addr + m.off, ty: m.ty, member: Some(m), depth: 0 });
            }
            // Os campos de uma estrutura sem nome contam como da de fora.
            match m.ty {
                Ty::Struct(inner) if m.name.is_empty() && m.mods.is_empty() => self.named(inner, addr + m.off, name),
                _ => None,
            }
        })
    }

    /// Segue um caminho como `alias[3].head[0].volMin`. Nada se um ponteiro no caminho é nulo.
    pub fn go(&self, from: Spot, path: &str) -> Option<Spot> {
        let mut s = from;
        for part in path.split('.') {
            let (name, rest) = part.split_once('[').unwrap_or((part, ""));
            while !Self::mods(s).is_empty() {
                s = self.step(s, 0)?;
            }
            let Ty::Struct(st) = s.ty else { return None };
            s = self.named(st, s.addr, name)?;
            for n in rest.split('[').filter(|n| !n.is_empty()) {
                s = self.step(s, n.trim_end_matches(']').parse().ok()?)?;
            }
        }
        Some(s)
    }

    fn fmt(s: Spot) -> Fmt {
        match (Self::mods(s).first(), s.ty) {
            (Some(Mod::Ptr { .. }), _) => Fmt::U4,
            (_, Ty::Enum(_, f) | Ty::Base(f)) => f,
            _ => Fmt::Void,
        }
    }

    pub fn number(&self, s: Spot) -> i64 {
        self.mem.number(s.addr, Zone::fmt(s), s.member.and_then(|m| m.bits)).unwrap_or(0)
    }

    pub fn float(&self, s: Spot) -> f32 {
        f32::from_bits(self.mem.u32(s.addr).unwrap_or(0))
    }

    /// O texto para o qual um campo aponta. Vazio se ele é nulo.
    pub fn string(&self, s: Spot) -> String {
        match self.mem.u32(s.addr) {
            Ok(v) if v != 0 => self.mem.cstr(v - 1).map(Cow::into_owned).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// O texto de um campo que guarda só o número dele na lista de textos do pacote.
    pub fn script(&self, s: Spot) -> String {
        let n = self.mem.get(s.addr, 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        self.mem.strings.get(usize::from(n)).filter(|_| n > 0).and_then(|&at| self.mem.u32(at).ok()).filter(|&p| p != 0).and_then(|p| self.mem.cstr(p - 1).ok()).map(Cow::into_owned).unwrap_or_default()
    }

    /// Os bytes de uma lista ou de um valor, como ficam na memória do jogo.
    pub fn raw(&self, s: Spot, len: usize) -> Option<&[u8]> {
        self.mem.get(s.addr, len).ok()
    }

    /// O recurso para o qual um campo aponta.
    pub fn target(&self, s: Spot) -> Option<usize> {
        self.by_addr.get(&self.mem.u32(s.addr).ok()?.checked_sub(1)?).copied()
    }
}

impl Zone {
    /// Muda o nome de recursos dentro da zona descompactada. Os outros recursos que usam um deles acompanham, porque
    /// apontam para o mesmo lugar.
    pub fn rename(game: Game, data: &[u8], names: &[NewName]) -> Result<Vec<u8>> {
        let map = Map::open(game, data)?;
        let lost = || Error::Invalid(tr("Este campo não está no arquivo", "This field is not in the file").into());
        let (mut swaps, mut fields) = (Vec::new(), Vec::new());
        // Os textos a mudar, com o ponteiro de cada recurso e o texto novo dele.
        let mut texts: BTreeMap<u32, HashMap<u32, Vec<u8>>> = BTreeMap::new();
        for n in names {
            let a = &map.zone.assets[n.index];
            let Some(slot) = map.title(n.index).filter(|_| !a.reference) else {
                return bad(t!("{} não pode mudar de nome", "{} cannot be renamed", a.name));
            };
            let Some(new) = n.name.chars().map(|c| u8::try_from(u32::from(c)).ok().filter(|&b| b != 0)).collect::<Option<Vec<u8>>>().filter(|v| !v.is_empty()) else {
                return bad(tr("O nome novo tem letras que o jogo não aceita", "The new name has letters that the game does not accept"));
            };
            texts.entry(map.zone.mem.u32(slot.addr)?.wrapping_sub(1)).or_default().insert(slot.addr, [&new[..], &[0]].concat());
            let root = map.root(n.index);
            let mut field = |path: &str, v: u32| -> Result<()> {
                let at = map.go(root, path).and_then(|s| map.file(s.addr));
                fields.push((at.ok_or_else(lost)?, v));
                Ok(())
            };
            match a.kind {
                // O código do nome liga a imagem ao pacote que tem os pixels dela.
                "image" if game != Game::WorldAtWar => {
                    let old = map.go(root, "hash").map_or(0, |s| map.number(s)) as u32;
                    if old == ipak::name_hash(&a.name) {
                        field("hash", ipak::name_hash(&n.name))?;
                    }
                }
                "keyvaluepairs" => {
                    let hash = names::code(&n.name);
                    for i in 0..map.go(root, "numVariables").map_or(0, |s| map.number(s)) {
                        field(&format!("keyValuePairs[{i}].namespaceHash"), hash)?;
                    }
                }
                // Um script compilado leva o próprio nome.
                "script" => {
                    let len = map.go(root, "len").map_or(0, |s| map.number(s)) as usize;
                    let from = map.go(root, "buffer[0]").and_then(|s| map.file(s.addr));
                    if let Some((at, old)) = from.and_then(|at| Some((at, data.get(at..at + len)?))) {
                        let new = named_script(old, &a.name, &n.name);
                        if new != old {
                            // Na zona, o script tem um zero a mais no fim, que não conta no tamanho.
                            field("len", new.len() as u32)?;
                            swaps.push(Swap { from: at..at + len + 1, table: 0, data: [&new[..], &[0]].concat() });
                        }
                    }
                }
                _ => {}
            }
        }
        let mut inline = Vec::new();
        for (at, new) in &texts {
            let place = map.file(*at).ok_or_else(lost)?;
            let old = &data[place..place + data[place..].iter().position(|&c| c == 0).unwrap_or(0) + 1];
            let users = map.texts.get(at).ok_or_else(lost)?;
            let first = users.first().and_then(|u| new.get(&u.slot));
            swaps.extend(first.map(|t| Swap { from: place..place + old.len(), table: 0, data: t.clone() }));
            // Quem dividia o texto com um que mudou passa a ter o seu próprio.
            for u in &users[1..] {
                let text = new.get(&u.slot).map(Vec::as_slice);
                if text.is_some() || first.is_some() {
                    fields.push((map.file(u.slot).ok_or_else(lost)?, FOLLOW));
                    inline.push((u.order, Swap { from: u.at..u.at, table: 0, data: text.unwrap_or(old).to_vec() }));
                }
            }
        }
        // Vários no mesmo lugar entram na ordem em que são lidos.
        inline.sort_by_key(|x| x.0);
        swaps.splice(0..0, inline.into_iter().map(|x| x.1));
        let out = Self::exchange(game, data, swaps, &fields)?;
        let new = Self::parse(game, &out, &|_, _| true)?;
        let want = |i: usize| names.iter().find(|n| n.index == i).map_or(map.zone.assets[i].name.as_str(), |n| n.name.as_str());
        let same = new.assets.len() == map.zone.assets.len() && new.assets.iter().enumerate().all(|(i, a)| a.kind == map.zone.assets[i].kind && a.name == want(i));
        ensure(same && new.leftover.last() == map.zone.leftover.last(), tr("A zona nova não passou na conferência", "The new zone did not pass the check"))?;
        Ok(out)
    }
}

/// Um script compilado do BO2 com outro nome por dentro. O novo entra no lugar do antigo, ou no fim se for maior.
pub fn named_script(data: &[u8], old: &str, new: &str) -> Vec<u8> {
    let mut out = data.to_vec();
    let at = u16le(data, 48).unwrap_or(0) as usize;
    let now = data.get(at..).and_then(|d| d.split(|&c| c == 0).next()).unwrap_or_default();
    if !data.starts_with(b"\x80GSC") || at < 64 || !now.eq_ignore_ascii_case(old.as_bytes()) {
        return out;
    }
    if new.len() <= now.len() {
        out[at..at + now.len()].fill(0);
        out[at..at + new.len()].copy_from_slice(new.as_bytes());
    } else if let Ok(end) = u16::try_from(data.len()) {
        out[48..50].copy_from_slice(&end.to_le_bytes());
        out.extend(new.bytes().chain([0]));
    }
    out
}
