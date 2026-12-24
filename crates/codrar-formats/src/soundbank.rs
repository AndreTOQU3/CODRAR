//! SABS e SABL do Black Ops II para PC (versão 14).
use crate::lang::tr;
use crate::*;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

const RATES: [u32; 9] = [8000, 12000, 16000, 24000, 32000, 44100, 48000, 96000, 192000];

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: u32,
    pub size: u32,
    pub offset: u32,
    pub frames: u32,
    pub rate: u32,
    pub channels: u8,
    pub looping: bool,
    /// 0 = PCM de 16 bits, 8 = FLAC.
    pub format: u8,
}

impl Entry {
    pub fn extension(&self) -> &'static str {
        match self.format {
            0 => "wav",
            8 => "flac",
            _ => "bin",
        }
    }
}

pub fn list(path: &Path) -> Result<Vec<Entry>> {
    let mut f = File::open(path)?;
    let total = f.metadata()?.len();
    let h = read_at(&mut f, 0, 72)?;
    ensure(h.starts_with(b"2UX#") && u32le(&h, 4)? == 14 && u32le(&h, 8)? == 20, tr("Banco de som não suportado", "Sound bank is not supported"))?;
    let count = u64::from(u32le(&h, 20)?);
    ensure(count <= 1_000_000, tr("Índice do banco de som inválido", "Invalid sound bank index"))?;
    let table = read_at(&mut f, u64le(&h, 40)?, count * 20)?;
    table
        .chunks_exact(20)
        .map(|t| {
            let e = Entry {
                id: u32le(t, 0)?,
                size: u32le(t, 4)?,
                offset: u32le(t, 8)?,
                frames: u32le(t, 12)?,
                rate: RATES.get(usize::from(t[16])).copied().unwrap_or(0),
                channels: t[17],
                looping: t[18] != 0,
                format: t[19],
            };
            ensure(u64::from(e.offset) + u64::from(e.size) <= total, tr("Som fora do arquivo", "Sound is outside the file"))?;
            Ok(e)
        })
        .collect()
}

/// Devolve um arquivo WAV ou FLAC completo.
pub fn read(path: &Path, e: &Entry) -> Result<Vec<u8>> {
    let data = read_at(&mut File::open(path)?, e.offset.into(), e.size.into())?;
    if e.format == 0 {
        ensure(e.rate > 0 && e.channels > 0, tr("Som PCM sem taxa ou canais", "PCM sound has no rate or channels"))?;
        return Ok(audio::wav_from_pcm(&data, e.rate, e.channels.into()));
    }
    Ok(data)
}

/// Muda, no próprio arquivo, quais sons repetem.
pub fn set_looping(path: &Path, loops: &HashMap<u32, bool>) -> Result<()> {
    let entries = list(path)?;
    let mut f = File::options().read(true).write(true).open(path)?;
    let table = u64le(&read_at(&mut f, 40, 8)?, 0)?;
    for (i, on) in entries.iter().enumerate().filter_map(|(i, e)| Some((i, loops.get(&e.id)?))) {
        f.seek(SeekFrom::Start(table + i as u64 * 20 + 18))?;
        f.write_all(&[u8::from(*on)])?;
    }
    Ok(f.sync_all()?)
}

/// Grava em `out` uma cópia do banco com outros sons no lugar dos que têm os índices dados. Cada som
/// novo entra com a taxa, os canais e o formato do antigo, que é o que o jogo espera ali.
pub fn replace(path: &Path, out: &Path, items: HashMap<usize, audio::Pcm>, progress: zone::Progress) -> Result<()> {
    use md5::Digest;
    let entries = list(path)?;
    let mut f = File::open(path)?;
    let head = read_at(&mut f, 0, 72)?;
    ensure(u32le(&head, 12)? == 16, tr("Banco de som não suportado", "Sound bank is not supported"))?;
    let mut table = read_at(&mut f, u64le(&head, 40)?, entries.len() as u64 * 20)?;
    let mut sums = read_at(&mut f, u64le(&head, 48)?, entries.len() as u64 * 16)?;
    let start = entries.iter().map(|e| e.offset).min().unwrap_or(0x800);

    let mut new = File::options().write(true).create(true).truncate(true).open(out)?;
    new.write_all(&read_at(&mut f, 0, start.into())?)?;
    let total: u64 = entries.iter().map(|e| u64::from(e.size)).sum();
    let (mut end, mut done, mut buffer) = (u64::from(start), 0, vec![0; 1 << 20]);
    let mut items = items;
    for (i, e) in entries.iter().enumerate() {
        let row = &mut table[i * 20..][..20];
        let at = end;
        if let Some(pcm) = items.remove(&i) {
            ensure(matches!(e.format, 0 | 8) && e.rate > 0 && e.channels > 0, tr("O som original usa um formato que não pode ser gravado", "The original sound uses a format that cannot be written"))?;
            let pcm = pcm.convert(e.rate, e.channels.into());
            ensure(!pcm.samples.is_empty(), tr("O som está vazio", "The sound is empty"))?;
            let data = if e.format == 8 { pcm.to_flac() } else { pcm.samples.iter().flat_map(|s| s.to_le_bytes()).collect() };
            new.write_all(&data)?;
            end += data.len() as u64;
            row[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
            row[12..16].copy_from_slice(&((pcm.samples.len() / usize::from(e.channels)) as u32).to_le_bytes());
            sums[i * 16..][..16].copy_from_slice(&md5::Md5::digest(&data));
        } else {
            f.seek(SeekFrom::Start(e.offset.into()))?;
            let mut left = e.size as usize;
            while left > 0 {
                let n = left.min(buffer.len());
                f.read_exact(&mut buffer[..n])?;
                new.write_all(&buffer[..n])?;
                left -= n;
            }
            end += u64::from(e.size);
        }
        ensure(end <= u32::MAX.into(), tr("O banco de som passaria do limite de 4 GB", "The sound bank would go over the 4 GB limit"))?;
        row[8..12].copy_from_slice(&(at as u32).to_le_bytes());
        done += u64::from(e.size);
        ensure(progress(done, total), tr("Operação cancelada", "Operation cancelled"))?;
    }
    let mut places = [0u64; 2];
    for (place, body) in places.iter_mut().zip([table, sums]) {
        let to = end.next_multiple_of(0x800);
        new.write_all(&vec![0; (to - end) as usize])?;
        new.write_all(&body)?;
        (*place, end) = (to, to + body.len() as u64);
    }
    let size = end.next_multiple_of(0x800);
    new.write_all(&vec![0; (size - end) as usize])?;
    // A soma do cabeçalho continua a mesma: o jogo a compara com a que está no FF.
    new.seek(SeekFrom::Start(32))?;
    [size, places[0], places[1]].iter().try_for_each(|v| new.write_all(&v.to_le_bytes()))?;
    new.sync_all()?;
    Ok(())
}
