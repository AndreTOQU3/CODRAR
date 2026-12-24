//! IPAK de PC do Black Ops II: índice por hash e blocos brutos ou LZO1X.
use crate::lang::tr;
use crate::t;
use crate::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

#[derive(Debug, Clone)]
pub struct Entry {
    pub name_hash: u32,
    pub data_hash: u32,
    pub offset: u64,
    pub stored: u32,
    /// Nome anotado no próprio pacote, quando há.
    pub name: Option<String>,
}

/// Partes do arquivo: tipo, posição, tamanho e quantidade de itens.
#[derive(Clone, Copy)]
struct Section {
    kind: u32,
    at: u32,
    size: u32,
    items: u32,
}

const INDEX: u32 = 1;
const DATA: u32 = 2;
/// Uma descrição em texto por imagem, com o nome dela.
const NOTES: u32 = 3;
/// As chaves das descrições, na mesma ordem.
const KEYS: u32 = 4;

/// Hash do nome da imagem, usado para ligar o FF ao IPAK.
pub fn name_hash(name: &str) -> u32 {
    name.bytes().fold(0u32, |h, c| h.wrapping_mul(33) ^ u32::from(c | 32))
}

/// Hash do conteúdo, que o FF também guarda.
pub fn data_hash(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum() & 0x1fff_ffff
}

fn sections(f: &mut File) -> Result<Vec<Section>> {
    let head = read_at(f, 0, 16)?;
    ensure(head.starts_with(b"KAPI") && u32le(&head, 4)? == 0x50000, tr("Versão de IPAK não suportada", "IPAK version is not supported"))?;
    let count = u32le(&head, 12)?;
    ensure((2..=128).contains(&count), tr("Seções IPAK inválidas", "Invalid IPAK sections"))?;
    let table = read_at(f, 16, u64::from(count) * 16)?;
    table.chunks_exact(16).map(|s| Ok(Section { kind: u32le(s, 0)?, at: u32le(s, 4)?, size: u32le(s, 8)?, items: u32le(s, 12)? })).collect()
}

/// Descrições do pacote, pela chave (nome, dados). Vazio se não houver ou se não forem do tipo conhecido.
fn notes(f: &mut File, all: &[Section]) -> Result<BTreeMap<(u32, u32), Vec<u8>>> {
    let Some(s) = all.iter().find(|s| s.kind == NOTES) else { return Ok(BTreeMap::new()) };
    let (data, mut p, mut out) = (read_at(f, s.at.into(), s.size.into())?, 0, BTreeMap::new());
    for _ in 0..s.items {
        let Ok(head) = slice(&data, p, 16) else { return Ok(BTreeMap::new()) };
        let len = u32le(head, 8)? as usize;
        let Ok(text) = slice(&data, p + 16, len) else { return Ok(BTreeMap::new()) };
        out.insert((u32le(head, 4)?, u32le(head, 0)?), text.to_vec());
        p += 16 + len;
    }
    Ok(out)
}

pub fn list(path: &Path) -> Result<Vec<Entry>> {
    let mut f = File::open(path)?;
    let all = sections(&mut f)?;
    let find = |kind| all.iter().rev().find(|s| s.kind == kind).copied();
    let (Some(index), Some(data)) = (find(INDEX), find(DATA)) else {
        return bad(tr("IPAK sem índice ou sem dados", "IPAK has no index or no data"));
    };
    ensure(u64::from(index.items) * 16 <= u64::from(index.size), tr("Índice IPAK inválido", "Invalid IPAK index"))?;
    let notes = notes(&mut f, &all)?;
    let table = read_at(&mut f, index.at.into(), u64::from(index.items) * 16)?;
    table
        .chunks_exact(16)
        .map(|t| {
            let (data_hash, name_hash) = (u32le(t, 0)?, u32le(t, 4)?);
            let (off, size) = (u32le(t, 8)?, u32le(t, 12)?);
            ensure(u64::from(off) + u64::from(size) <= u64::from(data.size), tr("Entrada IPAK fora dos dados", "IPAK entry is outside the data"))?;
            let name = notes.get(&(name_hash, data_hash)).and_then(|n| {
                let text = std::str::from_utf8(n).ok()?;
                let name = text.lines().find_map(|l| l.strip_prefix("iwi: images/"))?.strip_suffix(".iwi")?;
                (self::name_hash(name) == name_hash).then(|| name.to_owned())
            });
            Ok(Entry { data_hash, name_hash, offset: u64::from(data.at) + u64::from(off), stored: size, name })
        })
        .collect()
}

pub fn read(path: &Path, e: &Entry) -> Result<Vec<u8>> {
    let body = read_at(&mut File::open(path)?, e.offset, e.stored.into())?;
    let mut out = Vec::new();
    let mut p = 0usize;
    while p < body.len() {
        let head = slice(&body, p, 128)?;
        let info = u32le(head, 0)?;
        let count = (info >> 24) as usize;
        ensure(count <= 31, tr("Bloco IPAK inválido", "Invalid IPAK block"))?;
        p += 128;
        let mut first = true;
        for i in 1..=count {
            let cmd = u32le(head, i * 4)?;
            let (len, mode) = ((cmd & 0xff_ffff) as usize, cmd >> 24);
            let part = slice(&body, p, len)?;
            p += len;
            if mode == 0xcf {
                continue; // preenchimento
            }
            if first {
                ensure(out.len() & 0xff_ffff == (info & 0xff_ffff) as usize, tr("Blocos IPAK fora de ordem", "IPAK blocks are out of order"))?;
                first = false;
            }
            match mode {
                0 => out.extend_from_slice(part),
                1 => lzo::decompress(part, &mut out, 0x10000)?,
                _ => return bad(t!("Compressão IPAK {mode} não suportada", "IPAK compression {mode} is not supported")),
            }
            ensure(out.len() as u64 <= MAX_ENTRY, tr("Entrada IPAK grande demais", "IPAK entry is too large"))?;
        }
        p = p.next_multiple_of(128);
    }
    ensure(!out.is_empty(), tr("Entrada IPAK vazia", "Empty IPAK entry"))?;
    ensure(data_hash(&out) == e.data_hash, tr("CRC da entrada IPAK não confere", "IPAK entry CRC does not match"))?;
    Ok(out)
}

/// Imagem que entra no pacote, no lugar de outra ou como item novo.
pub struct Insert {
    pub replace: Option<usize>,
    pub name: String,
    /// O número do nome, quando o nome mesmo não é conhecido.
    pub hash: Option<u32>,
    pub data: Vec<u8>,
}

const CHUNK: u64 = 0x8000;
/// O jogo lê oito pedaços por vez.
const WINDOW: u64 = 8 * CHUNK;

/// Blocos de uma entrada que começa em `start`, uma posição do arquivo múltipla de 128.
fn pack(data: &[u8], start: u64) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len() + data.len() / 128 + 1024);
    let mut window = start / CHUNK * CHUNK;
    let (mut head, mut count, mut done) = (0, 0, 0);
    let begin = |out: &mut Vec<u8>, done: usize| {
        let head = out.len();
        out.resize(head + 128, 0);
        out[head..head + 4].copy_from_slice(&(done as u32 & 0xff_ffff).to_le_bytes());
        head
    };
    begin(&mut out, 0);
    while done < data.len() {
        let room = (WINDOW + window).saturating_sub(start + out.len() as u64);
        if count == 31 || room == 0 {
            out.resize(out.len().next_multiple_of(128), 0xa7);
            let left = CHUNK - (start + out.len() as u64) % CHUNK;
            // Um cabeçalho sozinho no fim do pedaço não serve para nada: pula para o próximo.
            if left <= 128 || room == 0 && left < CHUNK {
                let skip = out.len();
                out.resize(skip + left as usize, 0xa7);
                out[skip..skip + 128].fill(0);
                out[skip + 3] = 1;
                out[skip + 4..skip + 8].copy_from_slice(&(0xcf00_0000 | (left as u32 - 128)).to_le_bytes());
            }
            if (start + out.len() as u64) % CHUNK == 0 {
                window = start + out.len() as u64;
            }
            (head, count) = (begin(&mut out, done), 0);
            continue;
        }
        let len = (data.len() - done).min(0x7f00).min(room as usize);
        out.extend_from_slice(&data[done..done + len]);
        count += 1;
        out[head + count * 4..][..4].copy_from_slice(&(len as u32).to_le_bytes());
        out[head + 3] = count as u8;
        done += len;
    }
    out
}

/// Um pacote sem nenhuma imagem, com as duas partes que todo IPAK tem.
pub fn blank(out: &Path) -> Result<()> {
    let mut b = b"KAPI".to_vec();
    [0x50000, 0x10000, 2, DATA, 0x8000, 0, 0, INDEX, 0x8000, 0, 0u32].iter().for_each(|v| b.extend(v.to_le_bytes()));
    b.resize(0x10000, 0xa7);
    Ok(std::fs::write(out, b)?)
}

/// Grava em `out` uma cópia do pacote com as imagens novas e sem as de `remove`. O espaço das que saem é
/// fechado em pedaços inteiros, para que os blocos das outras continuem alinhados.
pub fn change(path: &Path, out: &Path, items: &[Insert], remove: &HashSet<usize>, progress: zone::Progress) -> Result<()> {
    let mut f = File::open(path)?;
    let mut all = sections(&mut f)?;
    let mut entries = list(path)?;
    let mut notes = notes(&mut f, &all)?;
    let find = |all: &[Section], kind| all.iter().rposition(|s| s.kind == kind).unwrap_or(0);
    let data = all[find(&all, DATA)];
    let base = u64::from(data.at);
    ensure(base % 128 == 0 && base >= 16, tr("IPAK fora do padrão", "Unexpected IPAK layout"))?;
    let mut end = base + u64::from(data.size);
    let mut cuts: Vec<(u64, u64)> = Vec::new();
    for e in remove.iter().map(|&i| &entries[i]) {
        let (from, to) = (e.offset, e.offset + u64::from(e.stored));
        let shared = entries.iter().enumerate().any(|(i, o)| !remove.contains(&i) && o.offset < to && o.offset + u64::from(o.stored) > from);
        if !shared && from >= base && to <= end && to - from >= CHUNK && !cuts.iter().any(|c| c.0 == from) {
            cuts.push((from, (to - from) / CHUNK * CHUNK));
        }
    }
    cuts.sort_unstable();
    cuts.dedup_by(|b, a| b.0 < a.0 + a.1);
    for e in &mut entries {
        e.offset -= cuts.iter().filter(|c| c.0 < e.offset).map(|c| c.1).sum::<u64>();
    }

    let mut new = File::options().write(true).create(true).truncate(true).open(out)?;
    f.seek(SeekFrom::Start(0))?;
    let (mut at, mut buffer) = (0, vec![0; 4 << 20]);
    for &(cut, len) in cuts.iter().chain(&[(end, 0)]) {
        while at < cut {
            let n = (buffer.len() as u64).min(cut - at) as usize;
            f.read_exact(&mut buffer[..n])?;
            new.write_all(&buffer[..n])?;
            at += n as u64;
            ensure(progress(at, end), tr("Operação cancelada", "Operation cancelled"))?;
        }
        at = f.seek(SeekFrom::Start(cut + len))?;
    }
    end -= cuts.iter().map(|c| c.1).sum::<u64>();

    let mut same: HashMap<u64, usize> = HashMap::new();
    let leaves = |i: usize| remove.contains(&i);
    entries.iter().enumerate().filter(|e| !leaves(e.0)).for_each(|(_, e)| *same.entry(e.offset).or_default() += 1);
    for item in items {
        let key = (item.hash.unwrap_or_else(|| name_hash(&item.name)), data_hash(&item.data));
        let old = item.replace.map(|i| entries[i].clone());
        let name_hash = old.as_ref().map_or(key.0, |e| e.name_hash);
        if entries.iter().enumerate().any(|(i, e)| !leaves(i) && (e.name_hash, e.data_hash) == (name_hash, key.1)) {
            continue; // Já está no pacote, igual.
        }
        // Cabendo no lugar da antiga, o pacote não cresce.
        let mut at = end.next_multiple_of(128);
        if CHUNK - at % CHUNK <= 128 {
            at = at.next_multiple_of(CHUNK);
        }
        let mut blocks = Vec::new();
        if let Some(o) = old.as_ref().filter(|o| same[&o.offset] == 1 && o.offset % 128 == 0 && CHUNK - o.offset % CHUNK > 128) {
            blocks = pack(&item.data, o.offset);
            if blocks.len() <= o.stored as usize {
                at = o.offset;
            }
        }
        if at >= end {
            blocks = pack(&item.data, at);
            new.seek(SeekFrom::Start(end))?;
            new.write_all(&vec![0xa7; (at - end) as usize])?;
            end = at + blocks.len() as u64;
        }
        ensure(end - base <= u32::MAX.into(), tr("O IPAK passaria do limite de 4 GB", "The IPAK would go over the 4 GB limit"))?;
        new.seek(SeekFrom::Start(at))?;
        new.write_all(&blocks)?;
        *same.entry(at).or_default() += 1;
        let entry = Entry { name_hash, data_hash: key.1, offset: at, stored: blocks.len() as u32, name: None };
        match item.replace {
            Some(i) => {
                notes.remove(&(entries[i].name_hash, entries[i].data_hash));
                entries[i] = entry;
            }
            None => entries.push(entry),
        }
        if name_hash == key.0 && item.hash.is_none() {
            notes.insert((name_hash, key.1), format!("iwi: images/{}.iwi\nformat: UNKNOWN\noffset: 0\nsize: {}\n", item.name, item.data.len()).into_bytes());
        }
    }
    let mut i = 0;
    entries.retain(|e| {
        i += 1;
        if leaves(i - 1) {
            notes.remove(&(e.name_hash, e.data_hash));
        }
        !leaves(i - 1)
    });
    entries.sort_by_key(|e| (e.name_hash, e.data_hash));

    let i = find(&all, DATA);
    all[i].size = (end - base) as u32;
    all[i].items = entries.len() as u32;
    // Os nomes das imagens ficam anotados, como nos pacotes de DLC.
    for kind in [KEYS, NOTES] {
        if !all.iter().any(|s| s.kind == kind) && 16 * (all.len() as u64 + 2) <= base {
            all.push(Section { kind, at: 0, size: 0, items: 0 });
        }
    }
    let align = if base % 0x40000 == 0 { 0x40000 } else { CHUNK };
    let pad = |new: &mut File, end: u64| -> Result<u64> {
        let to = end.next_multiple_of(align);
        new.write_all(&vec![0xa7; (to - end) as usize])?;
        ensure(to <= u32::MAX.into(), tr("O IPAK passaria do limite de 4 GB", "The IPAK would go over the 4 GB limit"))?;
        Ok(to)
    };
    new.seek(SeekFrom::Start(end))?;
    for s in &mut all {
        let (mut body, mut items) = (Vec::new(), s.items);
        match s.kind {
            DATA => continue,
            INDEX => {
                items = entries.len() as u32;
                entries.iter().for_each(|e| [e.data_hash, e.name_hash, (e.offset - base) as u32, e.stored].iter().for_each(|v| body.extend(v.to_le_bytes())));
            }
            KEYS if !notes.is_empty() => {
                items = notes.len() as u32;
                notes.keys().for_each(|k| [k.1, k.0].iter().for_each(|v| body.extend(v.to_le_bytes())));
            }
            NOTES if !notes.is_empty() => {
                items = notes.len() as u32;
                for (k, text) in &notes {
                    [k.1, k.0, text.len() as u32, 0].iter().for_each(|v| body.extend(v.to_le_bytes()));
                    body.extend(text);
                }
            }
            _ => body = read_at(&mut f, s.at.into(), s.size.into())?,
        }
        end = pad(&mut new, end)?;
        *s = Section { kind: s.kind, at: end as u32, size: body.len() as u32, items };
        new.write_all(&body)?;
        end += body.len() as u64;
    }
    end = pad(&mut new, end)?;
    let mut head = b"KAPI".to_vec();
    [0x50000, end as u32, all.len() as u32].iter().for_each(|v: &u32| head.extend(v.to_le_bytes()));
    all.iter().flat_map(|s| [s.kind, s.at, s.size, s.items]).for_each(|v| head.extend(v.to_le_bytes()));
    new.seek(SeekFrom::Start(0))?;
    new.write_all(&head)?;
    new.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insere_substitui_e_guarda_o_nome() {
        let dir = std::env::temp_dir().join(format!("codrar-ipak-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.ipak"), dir.join("b.ipak"));
        blank(&a).unwrap();
        assert!(list(&a).unwrap().is_empty());
        let data = |seed: u32, len: usize| (0..len as u32).map(|i| (i.wrapping_mul(seed) >> 7) as u8).collect::<Vec<u8>>();
        let go = |from: &Path, to: &Path, items: Vec<Insert>| change(from, to, &items, &HashSet::new(), &|_, _| true).unwrap();
        // Tamanhos que passam por blocos, pedaços e janelas inteiras.
        let sizes = [1, 0x7f00, 0x7f01, 300_000, 5_000_000, 70];
        go(&a, &b, sizes.iter().enumerate().map(|(i, &n)| Insert { replace: None, name: format!("foto_{i}"), hash: None, data: data(i as u32 + 3, n) }).collect());
        let all = list(&b).unwrap();
        assert_eq!(all.len(), 6);
        assert!(all.is_sorted_by_key(|e| (e.name_hash, e.data_hash)));
        for e in &all {
            let i: usize = e.name.as_ref().unwrap()[5..].parse().unwrap();
            assert!(read(&b, e).unwrap() == data(i as u32 + 3, sizes[i]), "{i}");
        }
        // Trocar por uma menor não muda o tamanho; por uma maior, as outras continuam no lugar.
        let at = |all: &[Entry], n: &str| all.iter().position(|e| e.name.as_deref() == Some(n)).unwrap();
        for (len, grows) in [(200_000, false), (900_000, true)] {
            let all = list(&b).unwrap();
            go(&b, &a, vec![Insert { replace: Some(at(&all, "foto_3")), name: "foto_3".into(), hash: None, data: data(99, len) }]);
            let now = list(&a).unwrap();
            assert_eq!(now.len(), 6);
            assert!(read(&a, &now[at(&now, "foto_3")]).unwrap() == data(99, len));
            assert!(read(&a, &now[at(&now, "foto_4")]).unwrap() == data(7, 5_000_000));
            assert_eq!(a.metadata().unwrap().len() > b.metadata().unwrap().len(), grows);
        }
        // Apagar fecha o espaço, e as outras continuam inteiras. Dá para inserir na mesma vez.
        let all = list(&a).unwrap();
        let gone = HashSet::from([at(&all, "foto_1"), at(&all, "foto_4")]);
        let new = [Insert { replace: None, name: "foto_9".into(), hash: None, data: data(50, 400_000) }, Insert { replace: None, name: "1234ABCD".into(), hash: Some(0x1234_abcd), data: data(51, 900) }];
        change(&a, &b, &new, &gone, &|_, _| true).unwrap();
        let now = list(&b).unwrap();
        assert_eq!(now.len(), 6);
        let unnamed = now.iter().find(|e| e.name_hash == 0x1234_abcd).unwrap();
        assert!(unnamed.name.is_none() && read(&b, unnamed).unwrap() == data(51, 900));
        assert!(!now.iter().any(|e| matches!(e.name.as_deref(), Some("foto_1" | "foto_4"))));
        for (n, seed, len) in [("foto_0", 3, 1), ("foto_2", 5, 0x7f01), ("foto_3", 99, 900_000), ("foto_5", 8, 70), ("foto_9", 50, 400_000)] {
            assert!(read(&b, &now[at(&now, n)]).unwrap() == data(seed, len), "{n}");
        }
        assert!(b.metadata().unwrap().len() + 4_500_000 < a.metadata().unwrap().len());
        change(&b, &a, &[], &(0..6).collect(), &|_, _| true).unwrap();
        assert!(list(&a).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
