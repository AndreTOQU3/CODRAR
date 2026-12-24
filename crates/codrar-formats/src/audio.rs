//! Áudio dos três jogos: PCM, MS-ADPCM, FLAC e WMA.
use crate::lang::tr;
use crate::t;
use crate::*;

#[derive(Debug, Clone)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
    pub codec: &'static str,
}

/// WMA precisa do decodificador do Windows, chamado pela interface.
#[derive(Debug, Clone)]
pub struct Wma {
    pub rate: u32,
    pub channels: u16,
    pub block_align: u32,
    pub bytes_per_second: u32,
    pub extra: Vec<u8>,
    pub data: Vec<u8>,
    pub frames: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum Audio {
    Pcm(Pcm),
    Wma(Wma),
}

/// Cabeçalho `snd_asset` do BO1, sem os ponteiros.
#[derive(Debug, Clone)]
pub struct SndAsset {
    pub frames: u32,
    pub rate: u32,
    pub channels: u16,
    pub format: u32,
    /// 3 num som que se repete.
    pub flags: u32,
    pub seek_count: u32,
    pub size: u32,
}

/// Cabeçalho ocupado pelo `snd_asset` nos .wav dos IWD do BO1.
pub(crate) const T5_HEADER: usize = 2096;
const ADPCM_BLOCK: usize = 262;
pub(crate) const COEFFS: [(i32, i32); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];
pub(crate) const ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];

impl SndAsset {
    pub fn parse(b: &[u8]) -> Result<Self> {
        ensure(
            u32le(b, 0)? == 1 && u32le(b, 16)? == 0x830 && u32le(b, 20)? == 0x10600 && u32le(b, 24)? == 0x83000,
            tr("Som do BO1 inválido", "Invalid BO1 sound"),
        )?;
        let s = Self {
            frames: u32le(b, 4)?,
            rate: u32le(b, 8)?,
            channels: u32le(b, 12)?.min(255) as u16,
            format: u32le(b, 28)?,
            flags: u32le(b, 36)?,
            seek_count: u32le(b, 40)?,
            size: u32le(b, 48)?,
        };
        ensure((1..=8).contains(&s.channels) && (1000..=384_000).contains(&s.rate), tr("Som do BO1 inválido", "Invalid BO1 sound"))?;
        Ok(s)
    }

    pub fn decode(&self, data: &[u8]) -> Result<Audio> {
        let ch = usize::from(self.channels);
        match self.format {
            0 => Ok(Audio::Pcm(Pcm { rate: self.rate, channels: self.channels, samples: pcm16(data), codec: "PCM" })),
            6 => Ok(Audio::Pcm(Pcm {
                rate: self.rate,
                channels: self.channels,
                samples: adpcm(data, ch, ADPCM_BLOCK * ch, 512, &COEFFS, Some(self.frames as usize))?,
                codec: "MS-ADPCM",
            })),
            7 => {
                ensure(self.seek_count > 0 && data.len() as u32 % self.seek_count == 0, tr("Blocos WMA inválidos", "Invalid WMA blocks"))?;
                Ok(Audio::Wma(Wma {
                    rate: self.rate,
                    channels: self.channels,
                    block_align: data.len() as u32 / self.seek_count,
                    bytes_per_second: 6000 * u32::from(self.channels),
                    extra: vec![0, 0, 0, 0, 31, 0],
                    data: data.to_vec(),
                    frames: Some(self.frames),
                }))
            }
            n => bad(t!("Formato de som {n} do BO1 não suportado", "BO1 sound format {n} is not supported")),
        }
    }
}

pub fn is_audio(b: &[u8]) -> bool {
    b.starts_with(b"fLaC")
        || (b.starts_with(b"RIFF") && matches!(b.get(8..12), Some(b"WAVE" | b"XWMA")))
        || SndAsset::parse(b).is_ok()
}

pub fn decode(b: &[u8]) -> Result<Audio> {
    if b.starts_with(b"fLaC") {
        return flac(b).map(Audio::Pcm);
    }
    if b.starts_with(b"RIFF") {
        return riff(b);
    }
    let s = SndAsset::parse(b)?;
    s.decode(slice(b, T5_HEADER, s.size as usize)?)
}

fn flac(b: &[u8]) -> Result<Pcm> {
    let err = |e: claxon::Error| Error::Invalid(format!("FLAC: {e}"));
    let mut r = claxon::FlacReader::new(b).map_err(err)?;
    let info = r.streaminfo();
    let bits = info.bits_per_sample;
    let mut samples = Vec::new();
    for s in r.samples() {
        let s = s.map_err(err)?;
        samples.push(if bits > 16 { s >> (bits - 16) } else { s << (16 - bits) } as i16);
        ensure(samples.len() as u64 * 2 <= MAX_ENTRY, tr("FLAC grande demais", "FLAC is too large"))?;
    }
    Ok(Pcm { rate: info.sample_rate, channels: info.channels as u16, samples, codec: "FLAC" })
}

fn riff(b: &[u8]) -> Result<Audio> {
    let (mut fmt, mut data, mut p) = (None, None, 12usize);
    while let Ok(size) = u32le(b, p + 4) {
        let id = &b[p..p + 4];
        // Alguns arquivos declaram um tamanho maior que o conteúdo.
        let end = (p + 8).saturating_add(size as usize).min(b.len());
        match id {
            b"fmt " => fmt = Some(&b[p + 8..end]),
            b"data" => data = Some(&b[p + 8..end]),
            _ => {}
        }
        p = (p + 8).saturating_add(size as usize).saturating_add(size as usize & 1);
    }
    let (Some(f), Some(d)) = (fmt, data) else { return bad(tr("WAV sem formato ou sem dados", "WAV has no format or no data")) };
    let (tag, channels, rate, align, bits) =
        (u16le(f, 0)?, u16le(f, 2)?, u32le(f, 4)?, u16le(f, 12)?, u16le(f, 14)?);
    ensure((1..=8).contains(&channels) && (1000..=384_000).contains(&rate), tr("WAV com formato inválido", "WAV has an invalid format"))?;
    let pcm = |samples, codec| Ok(Audio::Pcm(Pcm { rate, channels, samples, codec }));
    match (tag, bits) {
        (1, 16) => pcm(pcm16(d), "PCM"),
        (1, 8) => pcm(d.iter().map(|&v| (i16::from(v) - 128) << 8).collect(), "PCM"),
        (1, 24) => pcm(d.chunks_exact(3).map(|v| i16::from_le_bytes([v[1], v[2]])).collect(), "PCM"),
        (2, _) => {
            let per_block = usize::from(u16le(f, 18)?);
            let coeffs = slice(f, 22, usize::from(u16le(f, 20)?) * 4)?
                .chunks_exact(4)
                .map(|c| (i16::from_le_bytes([c[0], c[1]]).into(), i16::from_le_bytes([c[2], c[3]]).into()))
                .collect::<Vec<_>>();
            pcm(adpcm(d, channels.into(), align.into(), per_block, &coeffs, None)?, "MS-ADPCM")
        }
        (0x161, _) => Ok(Audio::Wma(Wma {
            rate,
            channels,
            block_align: align.into(),
            bytes_per_second: u32le(f, 8)?,
            // xWMA costuma omitir estes bytes, que são constantes no WMA 2.
            extra: match f.get(18..) {
                Some(x) if x.len() >= 6 => x.to_vec(),
                _ => vec![0, 0, 0, 0, 31, 0],
            },
            data: d.to_vec(),
            frames: None,
        })),
        _ => bad(t!("Codec WAV 0x{tag:X} de {bits} bits não suportado", "WAV codec 0x{tag:X} with {bits} bits is not supported")),
    }
}

fn pcm16(b: &[u8]) -> Vec<i16> {
    b.chunks_exact(2).map(|v| i16::from_le_bytes([v[0], v[1]])).collect()
}

fn adpcm(
    data: &[u8],
    ch: usize,
    block: usize,
    per_block: usize,
    coeffs: &[(i32, i32)],
    frames: Option<usize>,
) -> Result<Vec<i16>> {
    ensure((1..=2).contains(&ch) && block > 7 * ch && per_block >= 2, tr("MS-ADPCM inválido", "Invalid MS-ADPCM"))?;
    ensure((data.len() / block + 1) as u64 * per_block as u64 * ch as u64 * 2 <= MAX_ENTRY, tr("Som grande demais", "Sound is too large"))?;
    let mut out = Vec::with_capacity(data.len() * 2);
    for b in data.chunks(block) {
        if b.len() < 7 * ch {
            break;
        }
        let s16 = |at: usize| i32::from(i16::from_le_bytes([b[at], b[at + 1]]));
        let mut state = [(0i32, 0i32, 0i32, 0i32, 0i32); 2]; // c1, c2, delta, s1, s2
        for (c, st) in state.iter_mut().enumerate().take(ch) {
            let Some(&(c1, c2)) = coeffs.get(usize::from(b[c])) else { return bad(tr("Preditor MS-ADPCM inválido", "Invalid MS-ADPCM predictor")) };
            *st = (c1, c2, s16(ch + 2 * c), s16(3 * ch + 2 * c), s16(5 * ch + 2 * c));
        }
        out.extend(state[..ch].iter().map(|s| s.4 as i16));
        out.extend(state[..ch].iter().map(|s| s.3 as i16));
        let nibbles = b[7 * ch..].iter().flat_map(|v| [v >> 4, v & 15]).take((per_block - 2) * ch);
        for (i, n) in nibbles.enumerate() {
            let s = &mut state[i % ch];
            let signed = if n & 8 != 0 { i32::from(n) - 16 } else { i32::from(n) };
            let v = (((s.3 * s.0 + s.4 * s.1) >> 8) + signed * s.2).clamp(-32768, 32767);
            s.4 = s.3;
            s.3 = v;
            s.2 = ((ADAPT[usize::from(n)] * s.2) >> 8).max(16);
            out.push(v as i16);
        }
    }
    if let Some(n) = frames {
        out.truncate(n * ch);
    }
    Ok(out)
}

pub fn wav_from_pcm(data: &[u8], rate: u32, channels: u16) -> Vec<u8> {
    let align = channels * 2;
    let mut w = Vec::with_capacity(44 + data.len());
    w.extend(b"RIFF");
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    w.extend(channels.to_le_bytes());
    w.extend(rate.to_le_bytes());
    w.extend((rate * u32::from(align)).to_le_bytes());
    w.extend(align.to_le_bytes());
    w.extend(b"\x10\0data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

impl Pcm {
    pub fn to_flac(&self) -> Vec<u8> {
        flac::encode(self.rate, self.channels, &self.samples)
    }

    /// Outra taxa e outra quantidade de canais, para o som entrar no lugar de um que já existe.
    pub fn convert(self, rate: u32, channels: u16) -> Self {
        let (from, to) = (usize::from(self.channels).max(1), usize::from(channels).max(1));
        let mut lanes: Vec<Vec<f32>> = (0..from).map(|c| self.samples.iter().skip(c).step_by(from).map(|&s| s.into()).collect()).collect();
        if to < from {
            // Menos canais: cada um recebe a média dos que ele representa.
            let mix = |c: usize| {
                let group: Vec<&Vec<f32>> = lanes.iter().skip(c).step_by(to).collect();
                let len = group.iter().map(|g| g.len()).min().unwrap_or(0);
                (0..len).map(|i| group.iter().map(|g| g[i]).sum::<f32>() / group.len() as f32).collect()
            };
            lanes = (0..to).map(mix).collect();
        }
        if rate != self.rate && rate > 0 && self.rate > 0 {
            lanes.iter_mut().for_each(|l| *l = resample(l, f64::from(self.rate) / f64::from(rate)));
        }
        let frames = lanes.iter().map(Vec::len).min().unwrap_or(0);
        let samples = (0..frames * to).map(|i| lanes[i % to % lanes.len()][i / to].round().clamp(-32768.0, 32767.0) as i16).collect();
        Self { rate, channels, samples, codec: self.codec }
    }

    /// O mesmo som mais alto ou mais baixo. O que passaria do limite é arredondado aos poucos, para não estourar.
    pub fn louder(&self, gain: f32) -> Self {
        let peak = self.samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        let over = f32::from(peak) * gain > 32767.0;
        let one = |&s: &i16| (level(f32::from(s) / 32768.0 * gain, over) * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        Self { rate: self.rate, channels: self.channels, samples: self.samples.iter().map(one).collect(), codec: self.codec }
    }

    pub fn to_wav(&self) -> Vec<u8> {
        let raw: Vec<u8> = self.samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        wav_from_pcm(&raw, self.rate, self.channels)
    }
}

/// Uma amostra já amplificada, que nunca passa de 1. Se nada no som passaria (`over`), ela fica como está.
fn level(x: f32, over: bool) -> f32 {
    const FREE: f32 = 0.7;
    if !over || x.abs() <= FREE { x } else { (FREE + (1.0 - FREE) * ((x.abs() - FREE) / (1.0 - FREE)).tanh()).copysign(x) }
}

/// Muda a taxa com um filtro sinc janelado. `step` é quanto se anda na origem a cada amostra nova.
pub(crate) fn resample(s: &[f32], step: f64) -> Vec<f32> {
    const HALF: f64 = 16.0;
    // Ao reduzir a taxa, o filtro também corta os agudos que não cabem nela.
    let cut = (1.0 / step).min(1.0);
    let reach = HALF / cut;
    (0..(s.len() as f64 / step) as usize)
        .map(|i| {
            let at = i as f64 * step;
            let (from, to) = ((at - reach).ceil().max(0.0) as usize, ((at + reach).floor() as usize).min(s.len() - 1));
            let (mut sum, mut total) = (0.0, 0.0);
            for (j, v) in s.iter().enumerate().take(to + 1).skip(from) {
                let x = (j as f64 - at) * cut;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                let weight = sinc * (0.5 + 0.5 * (std::f64::consts::PI * x / HALF).cos());
                sum += weight * f64::from(*v);
                total += weight;
            }
            (sum / total) as f32
        })
        .collect()
}

impl Audio {
    pub fn into_pcm(self) -> Result<Pcm> {
        match self {
            Self::Pcm(p) => Ok(p),
            Self::Wma(w) => wma::decode(&w),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muda_o_volume_sem_estourar() {
        let pcm = Pcm { rate: 48000, channels: 1, samples: vec![0, 1000, -1000, 20000, -30000], codec: "" };
        assert_eq!(pcm.louder(0.5).samples, [0, 500, -500, 10000, -15000]);
        assert_eq!(pcm.louder(1.0).samples, pcm.samples);
        let high = pcm.louder(3.0).samples;
        assert_eq!(high[..3], [0, 3000, -3000]);
        assert!(high[3] > 30000 && high[4] < -32000, "{high:?}");
    }

    #[test]
    fn muda_taxa_e_canais() {
        let tone = |rate: f64, i: usize| ((i as f64 / rate * 440.0 * std::f64::consts::TAU).sin() * 10000.0) as i16;
        let stereo = Pcm { rate: 44100, channels: 2, samples: (0..88200).map(|i| tone(44100.0, i / 2)).collect(), codec: "PCM" };
        let mono = stereo.clone().convert(48000, 1);
        assert_eq!((mono.rate, mono.channels, mono.samples.len()), (48000, 1, 48000));
        let error = (100..47900).map(|i| (i32::from(mono.samples[i]) - i32::from(tone(48000.0, i))).abs()).max();
        assert!(error < Some(60), "{error:?}");
        let back = mono.convert(48000, 2);
        assert!(back.samples.len() == 96000 && back.samples.chunks(2).all(|p| p[0] == p[1]));
        assert_eq!(stereo.clone().convert(44100, 2).samples, stereo.samples);
    }
}
