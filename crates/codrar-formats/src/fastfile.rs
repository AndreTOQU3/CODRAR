//! Identificação de FastFiles de PC e leitura dos sons embutidos nos FF do BO1.
//! A leitura da zona descompactada fica em `zone`.
use crate::lang::tr;
use crate::t;
use crate::sound::{Coded, Shape};
use crate::{audio::SndAsset, *};
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Game {
    #[serde(rename = "waw")]
    WorldAtWar,
    #[serde(rename = "bo1")]
    BlackOps,
    #[serde(rename = "bo2")]
    BlackOps2,
}

/// A versão dos FastFiles de cada jogo, na ordem de `Game`.
const VERSIONS: [u32; 3] = [0x183, 0x1d9, 0x93];

pub fn detect(path: &Path) -> Result<Game> {
    let h = read_at(&mut File::open(path)?, 0, 12)?;
    ensure(&h[..4] == b"IWff" || &h[..4] == b"TAff", tr("Não é um FastFile de PC", "Not a PC FastFile"))?;
    let v = u32le(&h, 8)?;
    match VERSIONS.iter().position(|&x| x == v) {
        Some(i) => Ok([Game::WorldAtWar, Game::BlackOps, Game::BlackOps2][i]),
        None => bad(t!("Versão de FastFile 0x{v:X} não suportada", "FastFile version 0x{v:X} is not supported")),
    }
}

/// Som carregado do BO1, com a posição dele na zona descompactada.
#[derive(Debug, Clone)]
pub struct Sound {
    pub name: String,
    pub info: SndAsset,
    pub offset: usize,
    /// Onde começam os campos de `snd_asset`.
    head: usize,
}

/// Lugar de um som na zona do WaW ou do BO1, para trocá-lo.
pub struct Place {
    pub name: String,
    head: usize,
    table: usize,
    data: std::ops::Range<usize>,
}

/// Os sons guardados dentro de um FF de WaW ou BO1.
pub fn places(game: Game, zone: &[u8]) -> Vec<Place> {
    match game {
        Game::WorldAtWar => waw_places(zone),
        Game::BlackOps => sounds(zone)
            .into_iter()
            .map(|s| Place { head: s.head, table: s.info.seek_count as usize * 4, data: s.offset..s.offset + s.info.size as usize, name: s.name })
            .collect(),
        Game::BlackOps2 => Vec::new(),
    }
}

/// No WaW, um `LoadedSound` é o ponteiro do nome, o dos dados e o tamanho. Depois vêm o nome e um WAV inteiro.
fn waw_places(zone: &[u8]) -> Vec<Place> {
    let mut out = Vec::new();
    let mut p = 0;
    while let Some(i) = zone.get(p..).and_then(|z| z.windows(4).position(|w| w == b"RIFF")) {
        let start = p + i;
        p = start + 4;
        let place = || {
            let end = start.checked_sub(1).filter(|&e| zone[e] == 0)?;
            let len = zone[..end].iter().rev().take(256).position(|c| !(32..127).contains(c))?;
            let head = (end - len).checked_sub(12)?;
            let size = u32le(zone, head + 8).ok()? as usize;
            let sound = matches!(zone.get(start + 8..start + 12), Some(b"WAVE" | b"XWMA"));
            let name = String::from_utf8(zone[end - len..end].to_vec()).ok()?;
            (sound && len > 0 && zone[head..head + 8] == [0xff; 8] && size > 12 && start + size <= zone.len()).then_some(Place { name, head, table: 0, data: start..start + size })
        };
        if let Some(x) = place() {
            p = x.data.end;
            out.push(x);
        }
    }
    out
}

impl Place {
    pub fn data<'a>(&self, zone: &'a [u8]) -> &'a [u8] {
        &zone[self.data.clone()]
    }

    /// A taxa, os canais e se o som se repete.
    pub fn shape(&self, game: Game, zone: &[u8]) -> Option<Shape> {
        let from = if game == Game::BlackOps { self.head } else { self.data.start };
        Shape::of(zone.get(from..)?, self.data.len())
    }
}

/// Troca sons de um FF de WaW ou BO1 e grava o resultado em `out`.
pub fn replace_sounds(path: &Path, out: &Path, find: &dyn Fn(&[Place], &[u8]) -> Result<Vec<(usize, Coded)>>, progress: crate::zone::Progress) -> Result<()> {
    let game = detect(path)?;
    let data = inflate(path, &|n, total| progress(n / 4, total))?;
    let places = places(game, &data);
    let (mut swaps, mut fields) = (Vec::new(), Vec::new());
    for (i, new) in find(&places, &data)? {
        let p = &places[i];
        let bytes = if game == Game::WorldAtWar {
            let bytes = new.waw(false);
            fields.push((p.head + 8, bytes.len() as u32));
            bytes
        } else {
            // Os ponteiros dos dados e do nome ficam como estão. O da tabela de busca some com ela.
            fields.extend(new.fields().into_iter().enumerate().take(13).map(|(k, v)| (p.head + k * 4, v)));
            new.data
        };
        swaps.push(crate::zone::Swap { from: p.data.start - p.table..p.data.end, table: p.table, data: bytes });
    }
    let new = crate::zone::Zone::exchange(game, &data, swaps, &fields)?;
    drop(data);
    let total = new.len() as u64;
    ensure(progress(total / 2, total), tr("Operação cancelada", "Operation cancelled"))?;
    let head = read_at(&mut File::open(path)?, 0, 12)?;
    deflate(&head, &new, out, &|n| progress(total / 2 + n / 2, total))
}

/// Grava um FF de WaW ou BO1 a partir dos 12 primeiros bytes e da zona.
fn deflate(head: &[u8], zone: &[u8], out: &Path, progress: &(dyn Fn(u64) -> bool + Sync)) -> Result<()> {
    use std::io::Write;
    let mut file = std::io::BufWriter::new(File::create(out)?);
    file.write_all(head)?;
    let mut z = flate2::write::ZlibEncoder::new(file, flate2::Compression::default());
    for (i, part) in zone.chunks(4 << 20).enumerate() {
        z.write_all(part)?;
        ensure(progress((i as u64 + 1) * (4 << 20)), tr("Operação cancelada", "Operation cancelled"))?;
    }
    z.finish()?.flush()?;
    Ok(())
}

/// Zona inteira descompactada, dos três jogos. `progress` recebe os bytes lidos e o total do arquivo.
pub fn inflate(path: &Path, progress: crate::zone::Progress) -> Result<Vec<u8>> {
    let game = detect(path)?;
    let file = std::fs::read(path)?;
    if game == Game::BlackOps2 {
        return inflate_bo2(path, &file, progress);
    }
    // WaW e BO1: um único fluxo zlib depois de 12 bytes.
    let total = file.len() as u64;
    let mut z = flate2::read::ZlibDecoder::new(slice(&file, 12, file.len() - 12)?);
    let mut out = Vec::new();
    loop {
        let n = (&mut z).take(4 << 20).read_to_end(&mut out)?;
        ensure(progress(z.total_in(), total), tr("Operação cancelada", "Operation cancelled"))?;
        ensure(out.len() as u64 <= 4 * MAX_ENTRY, tr("Zona grande demais", "Zone is too large"))?;
        if n == 0 {
            return Ok(out);
        }
    }
}

/// Acerta o cabeçalho de um FF de WaW ou BO1 remontado, a partir do original. No BO2 não é preciso.
pub fn fix_rebuilt(original: &Path, rebuilt: &Path) -> Result<()> {
    let game = detect(rebuilt)?;
    if game == Game::BlackOps2 {
        return Ok(());
    }
    let mut data = inflate(rebuilt, &|_, _| true)?;
    let mut changed = crate::zone::Zone::fix_blocks(game, &mut data)?;
    // Total de texturas de fora do FF, usado na barra de carregamento. O Linker deixa zerado.
    let mut first = [0; 8];
    flate2::read::ZlibDecoder::new(File::open(original).and_then(|mut f| {
        f.read_exact(&mut [0; 12])?;
        Ok(f)
    })?)
    .read_exact(&mut first)?;
    if data[4..8] == [0; 4] && first[4..8] != [0; 4] {
        data[4..8].copy_from_slice(&first[4..8]);
        changed = true;
    }
    if changed {
        let head = read_at(&mut File::open(rebuilt)?, 0, 12)?;
        deflate(&head, &data, rebuilt, &|_| true)?;
    }
    Ok(())
}

/// Nome com que um FF de BO2 foi criado. Ele faz parte da cifra e vale mesmo depois de renomear o arquivo.
pub fn zone_name(path: &Path) -> Option<String> {
    let head = read_at(&mut File::open(path).ok()?, 0, 56).ok()?;
    let name = &head[24..];
    let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(32)];
    (head.starts_with(b"TAff0100") && !name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
}

/// O jogo lê em pedaços de 512 KB e nunca parte o tamanho de um bloco entre dois deles.
const BUFFER: usize = 0x80000;

/// Onde começam os blocos de um FF assinado do BO2: depois da marca, do nome e da assinatura.
const SIGNED: usize = 24 + 32 + 256;

/// Os blocos cifrados de um FF do BO2, na ordem do arquivo.
fn blocks(file: &[u8], mut at: usize) -> Result<Vec<&[u8]>> {
    let mut out = Vec::new();
    let mut buffered = at;
    loop {
        if buffered + 4 > BUFFER {
            at += BUFFER - buffered;
            buffered = 0;
        }
        let Ok(n) = u32le(file, at) else { break };
        if n == 0 {
            break;
        }
        ensure(n <= 0x8000, tr("Bloco de BO2 inválido", "Invalid BO2 block"))?;
        out.push(slice(file, at + 4, n as usize)?);
        at += 4 + n as usize;
        buffered = (buffered + 4 + n as usize) % BUFFER;
    }
    Ok(out)
}

/// Copia um FF assinado do BO2 sem a assinatura. Alguns mods têm uma que não confere, e o OpenAssetTools recusa esses arquivos.
/// O conteúdo fica igual. O nome da cópia precisa ser o que está gravado no original.
pub fn unsigned(original: &Path, copy: &Path) -> Result<()> {
    let file = std::fs::read(original)?;
    ensure(slice(&file, 0, 8)? == b"TAff0100", tr("Compressão de BO2 não suportada", "Unsupported BO2 compression"))?;
    Ok(std::fs::write(copy, joined(&blocks(&file, SIGNED)?))?)
}

/// Um FF do BO2 sem assinatura, a partir dos blocos já cifrados.
fn joined(blocks: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(blocks.iter().map(|b| b.len() + 4).sum::<usize>() + 256);
    out.extend_from_slice(b"TAffu100");
    out.extend_from_slice(&VERSIONS[2].to_le_bytes());
    for b in blocks {
        let left = BUFFER - out.len() % BUFFER;
        if left < 4 {
            out.resize(out.len() + left, 0);
        }
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    }
    // Como nos arquivos do jogo, o fim tem pelo menos 64 zeros.
    out.resize((out.len() + 64).next_multiple_of(64), 0);
    out
}

/// Grava um FF a partir da zona descompactada. `name` é o nome do arquivo sem a extensão: no BO2, ele faz parte da
/// cifra, e o arquivo só abre com esse nome.
pub fn write(game: Game, name: &str, zone: &[u8], out: &Path, progress: &(dyn Fn(u64) -> bool + Sync)) -> Result<()> {
    if game != Game::BlackOps2 {
        let mut head = b"IWffu100".to_vec();
        head.extend(VERSIONS[game as usize].to_le_bytes());
        return deflate(&head, zone, out, progress);
    }
    ensure(!name.is_empty(), tr("FastFile sem nome", "FastFile without a name"))?;
    let name = &name.as_bytes()[..name.len().min(31)];
    let done = std::sync::atomic::AtomicU64::new(0);
    // Um bloco que não diminui ainda precisa caber em 32 KB.
    let chunks: Vec<&[u8]> = zone.chunks(0x7fc0).collect();
    let run = |stream: usize| -> Result<Vec<Vec<u8>>> {
        let mut cipher = Cipher::new(name, stream);
        let mut all = Vec::new();
        for chunk in chunks.iter().skip(stream).step_by(4) {
            let mut data = Vec::with_capacity(0x8000);
            flate2::read::DeflateEncoder::new(*chunk, flate2::Compression::best()).read_to_end(&mut data)?;
            ensure(data.len() <= 0x8000, tr("Bloco de BO2 inválido", "Invalid BO2 block"))?;
            cipher.close(&mut data);
            all.push(data);
            let n = done.fetch_add(chunk.len() as u64, std::sync::atomic::Ordering::Relaxed);
            ensure(progress(n), tr("Operação cancelada", "Operation cancelled"))?;
        }
        Ok(all)
    };
    let parts = streams(&run)?;
    let order: Vec<&[u8]> = (0..chunks.len()).map(|i| parts[i % 4][i / 4].as_slice()).collect();
    Ok(std::fs::write(out, joined(&order))?)
}

/// Um FF sem nenhum item, para receber os primeiros.
pub fn blank(game: Game, name: &str, out: &Path) -> Result<()> {
    let blocks = crate::schema::of(game).blocks.len();
    // O tamanho do conteúdo, o das texturas de fora, o de cada bloco e, no conteúdo, as listas vazias.
    let list = if game == Game::BlackOps2 { 24 } else { 16 };
    let mut zone = vec![0; 8 + blocks * 4 + list];
    zone[..4].copy_from_slice(&(list as u32).to_le_bytes());
    zone[8..12].copy_from_slice(&(list as u32).to_le_bytes());
    write(game, name, &zone, out, &|_| true)
}

/// Roda os quatro fluxos de um FF do BO2 ao mesmo tempo.
fn streams(run: &(dyn Fn(usize) -> Result<Vec<Vec<u8>>> + Sync)) -> Result<Vec<Vec<Vec<u8>>>> {
    std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|i| s.spawn(move || run(i))).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| bad(tr("Falha ao ler a zona", "Failed to read the zone")))).collect()
    })
}

/// A cifra de um dos fluxos do BO2. A chave de cada bloco vem do nome do arquivo e do conteúdo dos blocos anteriores.
struct Cipher {
    hashes: Vec<u8>,
    stream: usize,
    next: usize,
}

impl Cipher {
    fn new(name: &[u8], stream: usize) -> Self {
        Self { hashes: (0..200 * 5 * 4).flat_map(|i| [name[i % name.len()]; 4]).collect(), stream, next: 0 }
    }

    fn slot(&self) -> usize {
        (self.next % 200 * 4 + self.stream) * 20
    }

    fn mask(&self, data: &mut [u8]) {
        salsa20(data, self.hashes[self.slot()..][..8].try_into().unwrap_or_default());
    }

    fn advance(&mut self, plain: &[u8]) {
        use sha1::Digest;
        self.next += 1;
        let at = self.slot();
        self.hashes[at..at + 20].iter_mut().zip(sha1::Sha1::digest(plain)).for_each(|(a, b)| *a ^= b);
    }

    /// Decifra um bloco.
    fn open(&mut self, data: &mut [u8]) {
        self.mask(data);
        self.advance(data);
    }

    /// Cifra um bloco.
    fn close(&mut self, data: &mut [u8]) {
        let slot = self.slot();
        let iv = self.hashes[slot..slot + 8].try_into().unwrap_or_default();
        self.advance(data);
        salsa20(data, iv);
    }
}

/// O nome de um .ff, sem a extensão. Uma cópia guardada como `mod.ff.bak` ainda é o `mod`.
pub fn stem(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.len().checked_sub(4).and_then(|n| name.split_at_checked(n)).filter(|x| x.1.eq_ignore_ascii_case(".bak") && x.0.contains('.')).map_or(&*name, |x| x.0);
    name.rsplit_once('.').map_or(name, |x| x.0).to_owned()
}

/// BO2: quatro fluxos intercalados em blocos de até 32 KB, cifrados com Salsa20 e comprimidos.
fn inflate_bo2(path: &Path, file: &[u8], progress: crate::zone::Progress) -> Result<Vec<u8>> {
    let (mut at, mut name) = (12, stem(path).into_bytes());
    match slice(file, 0, 8)? {
        b"TAff0100" => {
            ensure(slice(file, 12, 8)? == b"PHEEBs71", tr("Cabeçalho de BO2 desconhecido", "Unknown BO2 header"))?;
            // O nome gravado vale mesmo que o arquivo tenha sido renomeado.
            let n = slice(file, 24, 32)?;
            name = n[..n.iter().position(|&c| c == 0).unwrap_or(32)].to_vec();
            at = SIGNED;
        }
        b"TAffu100" | b"TAsvu100" => {}
        _ => return bad(tr("Compressão de BO2 não suportada", "Unsupported BO2 compression")),
    }
    let plain = &file[..8] == b"TAsvu100";
    ensure(!name.is_empty(), tr("FastFile sem nome", "FastFile without a name"))?;
    name.truncate(31);
    let mut chunks: [Vec<&[u8]>; 4] = Default::default();
    for (i, b) in blocks(file, at)?.into_iter().enumerate() {
        chunks[i % 4].push(b);
    }
    let (done, total) = (std::sync::atomic::AtomicU64::new(0), file.len() as u64);
    let run = |stream: usize| -> Result<Vec<Vec<u8>>> {
        let mut cipher = Cipher::new(&name, stream);
        let mut out = Vec::with_capacity(chunks[stream].len());
        for (i, chunk) in chunks[stream].iter().enumerate() {
            let mut data = chunk.to_vec();
            if !plain {
                cipher.open(&mut data);
            }
            let mut raw = Vec::with_capacity(0x8000);
            let read = flate2::read::DeflateDecoder::new(&data[..]).take(0x8001).read_to_end(&mut raw);
            // Sem assinatura, o nome não está gravado: com outro, a cifra já não bate no primeiro bloco.
            if &file[..8] == b"TAffu100" && i == 0 {
                let why = tr("Este .ff do Black Ops II não tem assinatura e só abre com o nome com que foi criado. Volte o nome antigo do arquivo", "This Black Ops II .ff is unsigned and only opens under the name it was created with. Restore the old file name");
                ensure(read.is_ok(), why)?;
            }
            read?;
            ensure(raw.len() <= 0x8000, tr("Bloco de BO2 inválido", "Invalid BO2 block"))?;
            out.push(raw);
            let n = done.fetch_add(chunk.len() as u64, std::sync::atomic::Ordering::Relaxed);
            ensure(i % 32 != 0 || progress(n, total), tr("Operação cancelada", "Operation cancelled"))?;
        }
        Ok(out)
    };
    let parts = streams(&run)?;
    let size: usize = parts.iter().flatten().map(Vec::len).sum();
    ensure(size as u64 <= 4 * MAX_ENTRY, tr("Zona grande demais", "Zone is too large"))?;
    let mut out = Vec::with_capacity(size);
    for i in 0..parts[0].len() {
        parts.iter().filter_map(|p| p.get(i)).for_each(|c| out.extend_from_slice(c));
    }
    Ok(out)
}

/// Chave pública dos FastFiles de BO2 para PC.
const KEY: [u32; 8] = [0x2F8A1D64, 0xA63A1DE3, 0xC9BB2236, 0x228785CE, 0xF8B0429D, 0x41929BED, 0xB688BF30, 0xBE50DC5E];

fn salsa20(data: &mut [u8], iv: [u8; 8]) {
    let k = KEY;
    let w = |i: usize| u32::from_le_bytes([iv[i], iv[i + 1], iv[i + 2], iv[i + 3]]);
    let mut s = [
        0x61707865, k[0], k[1], k[2], k[3], 0x3320646e, w(0), w(4), 0, 0, 0x79622d32, k[4], k[5], k[6], k[7], 0x6b206574u32,
    ];
    for block in data.chunks_mut(64) {
        let mut x = s;
        let mut quarter = |a: usize, b: usize, c: usize, d: usize| {
            x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
            x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
            x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
            x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
        };
        for _ in 0..10 {
            quarter(0, 4, 8, 12);
            quarter(5, 9, 13, 1);
            quarter(10, 14, 2, 6);
            quarter(15, 3, 7, 11);
            quarter(0, 1, 2, 3);
            quarter(5, 6, 7, 4);
            quarter(10, 11, 8, 9);
            quarter(15, 12, 13, 14);
        }
        for (i, b) in block.iter_mut().enumerate() {
            *b ^= x[i / 4].wrapping_add(s[i / 4]).to_le_bytes()[i % 4];
        }
        s[8] = s[8].wrapping_add(1);
        if s[8] == 0 {
            s[9] = s[9].wrapping_add(1);
        }
    }
}

pub fn sounds(zone: &[u8]) -> Vec<Sound> {
    const MARK: [u8; 12] = [0x30, 8, 0, 0, 0, 6, 1, 0, 0, 0x30, 8, 0];
    let mut out = Vec::new();
    let mut p = 0;
    while let Some(i) = zone.get(p..).and_then(|z| z.windows(12).position(|w| w == MARK)) {
        let at = p + i;
        p = at + 12;
        if let Some(s) = at.checked_sub(16).and_then(|start| sound_at(zone, start)) {
            p = s.offset + s.info.size as usize;
            out.push(s);
        }
    }
    out
}

fn sound_at(zone: &[u8], start: usize) -> Option<Sound> {
    let info = SndAsset::parse(zone.get(start..)?).ok()?;
    let text = zone.get(start + 56..)?;
    let len = text.iter().take(512).position(|&c| c == 0)?;
    let name = std::str::from_utf8(&text[..len]).ok()?.replace('\\', "/");
    if name.is_empty() || name.contains(|c: char| c.is_control()) {
        return None;
    }
    let after = start + 56 + len + 1;
    let n = info.seek_count as usize;
    let offset = if n == 0 {
        after
    } else {
        // A tabela é alinhada na memória do jogo, não no arquivo.
        let limit = u64::from(info.frames) * u64::from(info.channels) * 2 + 0x4000;
        let table = (after..after + 4).find(|&at| {
            let v: Option<Vec<u32>> = (0..n.min(65536)).map(|i| u32le(zone, at + i * 4).ok()).collect();
            v.is_some_and(|v| v[0] >= 0x800 && v.is_sorted() && u64::from(v[v.len() - 1]) <= limit)
        })?;
        table + n * 4
    };
    slice(zone, offset, info.size as usize).ok()?;
    Some(Sound { name, info, offset, head: start })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zone::Zone;

    #[test]
    fn grava_e_le_de_volta_nos_tres_jogos() {
        let dir = std::env::temp_dir().join(format!("codrar-ff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Mais de 200 blocos por fluxo, para dar a volta na tabela da cifra, com trechos que não diminuem.
        let mut seed = 7u32;
        let data: Vec<u8> = (0..30_000_000u32).map(|i| if i >> 20 & 1 == 0 { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 24) as u8 } else { (i >> 9) as u8 }).collect();
        for (game, name) in [(Game::WorldAtWar, "mod"), (Game::BlackOps, "mod"), (Game::BlackOps2, "zm_um_nome_com_mais_de_trinta_e_uma_letras")] {
            let file = dir.join(format!("{name}.ff"));
            write(game, name, &data, &file, &|_| true).unwrap();
            assert_eq!(detect(&file).unwrap(), game);
            assert!(inflate(&file, &|_, _| true).unwrap() == data, "{game:?}");
            // A cópia do original, que fica ao lado, também abre.
            let kept = dir.join(format!("{name}.ff.bak"));
            std::fs::copy(&file, &kept).unwrap();
            assert!(inflate(&kept, &|_, _| true).unwrap() == data, "{game:?}");
            blank(game, name, &file).unwrap();
            let zone = Zone::open(&file, &|_, _| true).unwrap();
            assert!(zone.assets.is_empty() && zone.leftover.iter().all(|&n| n == 0), "{game:?} {:?}", zone.leftover);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
