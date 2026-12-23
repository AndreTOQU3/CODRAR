//! Lê sons em formatos comuns e grava nos formatos de WaW e BO1: MS-ADPCM em blocos de 512 amostras,
//! com o cabeçalho de 2096 bytes que os dois jogos usam.
use crate::audio::{self, COEFFS, Pcm, SndAsset, T5_HEADER};
use crate::lang::tr;
use crate::*;

/// Amostras de cada canal num bloco, e bytes que elas ocupam.
const FRAMES: usize = 512;
const BYTES: usize = 262;
/// Tamanho do pedaço que o jogo lê do disco por vez.
const PIECE: usize = 0x83000;

/// Lê um som dos jogos, ou WAV, FLAC, MP3, OGG, M4A, AAC, AIFF e CAF. `ext` ajuda a reconhecer o formato.
pub fn read(data: &[u8], ext: &str) -> Result<Pcm> {
    let own = audio::is_audio(data).then(|| audio::decode(data).and_then(audio::Audio::into_pcm));
    let pcm = match own {
        Some(Ok(p)) => p,
        // Um WAV pode trazer um codec que só o outro leitor conhece.
        Some(Err(e)) => common(data, ext).map_err(|_| e)?,
        None => common(data, ext)?,
    };
    ensure(!pcm.samples.is_empty() && pcm.rate > 0, tr("O som está vazio", "The sound is empty"))?;
    Ok(pcm)
}

fn common(data: &[u8], ext: &str) -> Result<Pcm> {
    use symphonia::core::errors::Error as Fail;
    use symphonia::core::formats::{TrackType, probe::Hint};
    let err = |e: Fail| Error::Invalid(format!("{} ({e})", tr("O formato deste som não é conhecido", "The format of this sound is not known")));
    let none = || Error::Invalid(tr("O arquivo não tem som", "The file has no sound").into());
    let source = symphonia::core::io::MediaSourceStream::new(Box::new(std::io::Cursor::new(data.to_vec())), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let mut format = symphonia::default::get_probe().probe(&hint, source, Default::default(), Default::default()).map_err(err)?;
    let track = format.default_track(TrackType::Audio).ok_or_else(none)?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(none)?;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(params, &Default::default()).map_err(err)?;
    let (mut samples, mut part): (Vec<i16>, Vec<i16>) = Default::default();
    let mut spec = None;
    // Um arquivo cortado no fim vale até onde dá para ler.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(b) => {
                let now = (b.spec().rate(), b.num_planes());
                ensure(*spec.get_or_insert(now) == now, tr("O som muda de formato no meio", "The sound changes format midway"))?;
                b.copy_to_vec_interleaved(&mut part);
                samples.extend_from_slice(&part);
                ensure(samples.len() as u64 * 2 <= MAX_ENTRY, tr("Som grande demais", "Sound is too large"))?;
            }
            Err(Fail::DecodeError(_) | Fail::IoError(_)) => {}
            Err(e) => return Err(err(e)),
        }
    }
    let (rate, planes) = spec.ok_or_else(none)?;
    Ok(Pcm { rate, channels: planes as u16, samples, codec: "PCM" })
}

/// O que o som novo herda do que ele substitui.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub rate: u32,
    pub channels: u16,
    pub looped: bool,
}

impl Shape {
    /// Um som novo, sem outro no lugar.
    pub fn new(pcm: &Pcm, limit: u32) -> Self {
        Self { rate: pcm.rate.min(limit), channels: pcm.channels.clamp(1, 2), looped: false }
    }

    /// `size` é o tamanho do arquivo inteiro. No WaW, só ele mostra que um som longo se repete.
    pub fn of(old: &[u8], size: usize) -> Option<Self> {
        let (rate, channels, looped) = match SndAsset::parse(old) {
            Ok(s) => (s.rate, s.channels, s.flags & 3 == 3),
            Err(_) => {
                let at = old.windows(4).position(|w| w == b"fmt ").filter(|_| old.starts_with(b"RIFF"))? + 8;
                (u32le(old, at + 4).ok()?, u16le(old, at + 2).ok()?, size > 2 * PIECE && size % PIECE == 0)
            }
        };
        // A taxa dos arquivos do jogo varia um pouco, para cada som ocupar blocos inteiros.
        let usual = [11025, 16000, 22050, 24000, 32000, 44100, 48000].into_iter().find(|r| rate.abs_diff(*r) * 50 < *r);
        Some(Self { rate: usual.unwrap_or(rate), channels: channels.clamp(1, 2), looped })
    }
}

/// Um som pronto para WaW ou BO1.
pub struct Coded {
    pub rate: u32,
    pub channels: u16,
    pub frames: u32,
    looped: bool,
    pub data: Vec<u8>,
}

impl Coded {
    pub fn new(pcm: Pcm, shape: Shape) -> Result<Self> {
        let pcm = whole(pcm.convert(shape.rate, shape.channels));
        ensure(!pcm.samples.is_empty(), tr("O som está vazio", "The sound is empty"))?;
        let ch = usize::from(pcm.channels);
        Ok(Self { rate: pcm.rate, channels: pcm.channels, frames: (pcm.samples.len() / ch) as u32, looped: shape.looped, data: encode(&pcm.samples, ch) })
    }

    /// Um som longo que se repete ocupa pedaços inteiros, e o que sobra do último traz o começo dele de novo.
    fn padded(&self, mut file: Vec<u8>) -> Vec<u8> {
        if self.looped && file.len() > 2 * PIECE {
            let more = file.len().next_multiple_of(PIECE) - file.len();
            file.extend(self.data.iter().cycle().take(more));
        }
        file
    }

    /// WAV do WaW, para um IWD (`disk`) ou para dentro de um FF.
    pub fn waw(&self, disk: bool) -> Vec<u8> {
        let block = (BYTES * usize::from(self.channels)) as u16;
        let mut w = Vec::with_capacity(T5_HEADER + self.data.len());
        w.extend(b"RIFF");
        w.extend(((T5_HEADER - 8 + self.data.len()) as u32).to_le_bytes());
        w.extend(b"WAVEfmt \x32\0\0\0\x02\0");
        w.extend(self.channels.to_le_bytes());
        w.extend(self.rate.to_le_bytes());
        w.extend(((u64::from(self.rate) * u64::from(block) / FRAMES as u64) as u32).to_le_bytes());
        w.extend(block.to_le_bytes());
        w.extend([4, 0, 32, 0, 0, 2, 7, 0]);
        w.extend(COEFFS.iter().flat_map(|c| [c.0 as i16, c.1 as i16]).flat_map(i16::to_le_bytes));
        w.extend(b"PRIV\xda\x07\0\0SNDS");
        w.extend([5, self.rate, self.channels.into(), self.frames, self.data.len() as u32].iter().flat_map(|v| v.to_le_bytes()));
        w.resize(T5_HEADER - 8, 0);
        w.extend(b"data");
        w.extend((self.data.len() as u32).to_le_bytes());
        w.extend(&self.data);
        if disk { self.padded(w) } else { w }
    }

    /// Os campos de `snd_asset` no BO1, sem os ponteiros.
    pub fn fields(&self) -> [u32; 14] {
        let flags = if self.looped { 3 } else { 0 };
        [1, self.frames, self.rate, self.channels.into(), T5_HEADER as u32, 0x10600, PIECE as u32, 6, if self.channels == 1 { 1 } else { 3 }, flags, 0, 0, self.data.len() as u32, 0]
    }

    /// Arquivo de som dos IWD do BO1.
    pub fn bo1(&self) -> Vec<u8> {
        let mut w: Vec<u8> = self.fields().iter().flat_map(|v| v.to_le_bytes()).collect();
        w.resize(T5_HEADER, 0);
        w.extend(&self.data);
        self.padded(w)
    }
}

/// Um som que já está no formato de um dos jogos entra como está.
pub fn is_waw(b: &[u8]) -> bool {
    b.starts_with(b"RIFF") && b.get(..200).is_some_and(|h| h.windows(12).any(|w| w.starts_with(b"PRIV") && w.ends_with(b"SNDS")))
}

pub fn is_bo1(b: &[u8]) -> bool {
    SndAsset::parse(b).is_ok()
}

/// Deixa o som com um número inteiro de blocos. Como nos arquivos dos jogos, a taxa muda um pouco para isso, em
/// vez de sobrar silêncio, que se ouviria numa repetição. Um som muito curto ganha silêncio.
fn whole(pcm: Pcm) -> Pcm {
    let ch = usize::from(pcm.channels.max(1));
    let n = pcm.samples.len() / ch;
    let to = n.next_multiple_of(FRAMES);
    if n == 0 || to == n {
        return pcm;
    }
    let mut samples = pcm.samples;
    if n < 16 * FRAMES {
        samples.resize(to * ch, 0);
        return Pcm { samples, ..pcm };
    }
    let lanes: Vec<Vec<f32>> = (0..ch)
        .map(|c| {
            let lane: Vec<f32> = samples.iter().skip(c).step_by(ch).map(|&s| s.into()).collect();
            let mut lane = audio::resample(&lane, n as f64 / to as f64);
            lane.resize(to, lane.last().copied().unwrap_or(0.0));
            lane
        })
        .collect();
    let samples = (0..to * ch).map(|i| lanes[i % ch][i / ch].round().clamp(-32768.0, 32767.0) as i16).collect();
    let rate = (f64::from(pcm.rate) * to as f64 / n as f64).round() as u32;
    Pcm { rate, samples, ..pcm }
}

/// MS-ADPCM. `s` tem um número inteiro de blocos.
fn encode(s: &[i16], ch: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 2 + s.len() / 64);
    for block in s.chunks(FRAMES * ch) {
        let lanes: Vec<Lane> = (0..ch).map(|c| Lane::best(&block.iter().skip(c).step_by(ch).map(|&v| v.into()).collect::<Vec<i32>>())).collect();
        out.extend(lanes.iter().map(|l| l.predictor));
        for field in [|l: &Lane| l.delta, |l: &Lane| l.start.1, |l: &Lane| l.start.0] {
            out.extend(lanes.iter().flat_map(|l| (field(l) as i16).to_le_bytes()));
        }
        let nibbles: Vec<u8> = (0..lanes[0].nibbles.len()).flat_map(|i| lanes.iter().map(move |l| l.nibbles[i])).collect();
        out.extend(nibbles.chunks(2).map(|n| n[0] << 4 | n[1]));
    }
    out
}

/// Um canal de um bloco.
struct Lane {
    predictor: u8,
    delta: i32,
    start: (i32, i32),
    nibbles: Vec<u8>,
}

impl Lane {
    /// Experimenta os sete preditores e fica com o de menor erro.
    fn best(x: &[i32]) -> Self {
        let tries = COEFFS.iter().enumerate().map(|(p, &(c1, c2))| {
            // O primeiro passo vem do erro médio no começo do bloco.
            let miss = |i: usize| (x[i] - ((x[i - 1] * c1 + x[i - 2] * c2) >> 8)).abs();
            let first = ((2..10).map(miss).sum::<i32>() / 32).clamp(16, 32767);
            let (mut delta, mut old, mut error) = (first, (x[0], x[1]), 0i64);
            let nibbles = x[2..]
                .iter()
                .map(|&v| {
                    let guess = (old.1 * c1 + old.0 * c2) >> 8;
                    let d = v - guess;
                    let n = ((d + d.signum() * delta / 2) / delta).clamp(-8, 7);
                    let got = (guess + n * delta).clamp(-32768, 32767);
                    error += i64::from(v - got).pow(2);
                    old = (old.1, got);
                    delta = ((audio::ADAPT[(n & 15) as usize] * delta) >> 8).max(16);
                    (n & 15) as u8
                })
                .collect();
            (error, Self { predictor: p as u8, delta: first, start: (x[0], x[1]), nibbles })
        });
        tries.min_by_key(|t| t.0).map(|t| t.1).unwrap_or(Self { predictor: 0, delta: 16, start: (0, 0), nibbles: vec![0; FRAMES - 2] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, channels: u16, frames: usize) -> Pcm {
        let ch = usize::from(channels);
        let samples = (0..frames * ch).map(|i| ((i / ch) as f64 / f64::from(rate) * 440.0 * (1 + i % ch) as f64 * std::f64::consts::TAU).sin() * 12000.0).map(|v| v as i16).collect();
        Pcm { rate, channels, samples, codec: "PCM" }
    }

    #[test]
    fn grava_e_le_de_volta() {
        for (channels, frames) in [(1, 512 * 40), (2, 512 * 40), (1, 30_000), (2, 700)] {
            let pcm = tone(44100, channels, frames);
            let shape = Shape { rate: 44100, channels, looped: false };
            let c = Coded::new(pcm.clone(), shape).unwrap();
            assert_eq!(c.frames as usize, frames.next_multiple_of(512));
            assert_eq!(c.data.len(), c.frames as usize / 512 * 262 * usize::from(channels));
            for file in [c.waw(true), c.bo1()] {
                assert_eq!(file.len(), 2096 + c.data.len());
                let back = audio::decode(&file).unwrap().into_pcm().unwrap();
                assert_eq!((back.rate, back.channels, back.samples.len()), (c.rate, channels, c.frames as usize * usize::from(channels)));
                assert_eq!(Shape::of(&file, file.len()), Some(shape));
                if frames % 512 == 0 {
                    let worst = pcm.samples.iter().zip(&back.samples).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max();
                    assert!(worst < Some(600), "{worst:?}");
                }
            }
            assert!(is_waw(&c.waw(true)) && is_bo1(&c.bo1()) && !is_waw(&pcm.to_wav()) && !is_bo1(&pcm.to_wav()));
        }
    }

    #[test]
    fn som_que_se_repete_ocupa_pedacos_inteiros() {
        let shape = Shape { rate: 44100, channels: 2, looped: true };
        let c = Coded::new(tone(44100, 2, 512 * 2200), shape).unwrap();
        for file in [c.waw(true), c.bo1()] {
            assert_eq!(file.len(), 3 * PIECE);
            let end = 2096 + c.data.len();
            assert_eq!(file[end..], c.data[..file.len() - end]);
            assert_eq!(Shape::of(&file, file.len()), Some(shape));
        }
        assert_eq!(c.waw(false).len(), 2096 + c.data.len());
    }
}
