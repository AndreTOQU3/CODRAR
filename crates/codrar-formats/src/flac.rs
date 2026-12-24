//! Codificador FLAC simples (preditores fixos), para os sons de streaming do BO2.

struct Bits {
    out: Vec<u8>,
    hold: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        self.hold = self.hold << bits | u64::from(value) & ((1 << bits) - 1);
        self.count += bits;
        while self.count >= 8 {
            self.count -= 8;
            self.out.push((self.hold >> self.count) as u8);
        }
    }
    fn unary(&mut self, zeros: u32) {
        for _ in 0..zeros / 32 {
            self.put(0, 32);
        }
        self.put(1, zeros % 32 + 1);
    }
    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

fn crc(data: &[u8], poly: u16, bits: u32) -> u16 {
    let top = 1 << (bits - 1);
    let sum = data.iter().fold(0u16, |mut c, &b| {
        c ^= u16::from(b) << (bits - 8);
        for _ in 0..8 {
            c = if c & top != 0 { c << 1 ^ poly } else { c << 1 };
        }
        c
    });
    if bits == 8 { sum & 0xff } else { sum }
}

/// Todos os sons do BO2 têm blocos deste tamanho. Com blocos maiores, o jogo toca só um chiado.
const BLOCK: usize = 1024;

/// O bloco com o nome do programa, do mesmo tamanho dos sons do jogo.
const MAKER: &[u8; 32] = b"CODRAR FLAC encoder             ";

/// Parâmetro de Rice com menos bits para um trecho, e quantos bits ele ocupa.
fn rice(part: &[u32]) -> (u32, u64) {
    let cost = |k: u32| part.iter().map(|&v| u64::from(v >> k) + 1 + u64::from(k)).sum::<u64>();
    let mean = part.iter().map(|&v| u64::from(v)).sum::<u64>() / part.len().max(1) as u64;
    let guess = (64 - mean.leading_zeros()).min(14);
    (guess.saturating_sub(2)..=(guess + 1).min(14)).map(|k| (k, cost(k))).min_by_key(|x| x.1).unwrap_or((0, 0))
}

fn subframe(w: &mut Bits, s: &[i32]) {
    if s.iter().all(|&v| v == s[0]) {
        w.put(0, 8);
        return w.put(s[0] as u32, 16);
    }
    // Diferenças sucessivas: a ordem que deixa os menores restos.
    let mut best = (u64::MAX, 0, Vec::new());
    let mut rest = s.to_vec();
    for order in 0..=4.min(s.len() - 1) {
        if order > 0 {
            for i in (order..s.len()).rev() {
                rest[i] -= rest[i - 1];
            }
        }
        let sum = rest[order..].iter().map(|v| u64::from(v.unsigned_abs())).sum();
        if sum < best.0 {
            best = (sum, order, rest[order..].to_vec());
        }
    }
    let (_, order, rest) = best;
    let folded: Vec<u32> = rest.iter().map(|&v| (v << 1 ^ v >> 31) as u32).collect();
    let split = |p: usize| -> Vec<(u32, u64, usize, usize)> {
        let size = s.len() >> p;
        (0..1 << p)
            .map(|i| {
                let (from, to) = ((i * size).max(order) - order, (i + 1) * size - order);
                let (k, bits) = rice(&folded[from..to]);
                (k, bits + 4, from, to)
            })
            .collect()
    };
    let fits = |p: &usize| s.len() % (1 << p) == 0 && s.len() >> p > order;
    let (p, parts) = (0..=5).filter(fits).map(|p| (p, split(p))).min_by_key(|x| x.1.iter().map(|q| q.1).sum::<u64>()).unwrap_or((0, vec![]));
    if parts.iter().map(|q| q.1).sum::<u64>() + 16 * order as u64 >= 16 * s.len() as u64 {
        w.put(2, 8); // sem compressão
        return s.iter().for_each(|&v| w.put(v as u32, 16));
    }
    w.put(0b0001_0000 | (order as u32) << 1, 8);
    s[..order].iter().for_each(|&v| w.put(v as u32, 16));
    w.put(p as u32, 6);
    for (k, _, from, to) in parts {
        w.put(k, 4);
        for &v in &folded[from..to] {
            w.unary(v >> k);
            w.put(v, k);
        }
    }
}

/// Amostras de 16 bits intercaladas, com 1 a 8 canais.
pub fn encode(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    use md5::Digest;
    let ch = usize::from(channels).clamp(1, 8);
    let frames = samples.len() / ch;
    let mut body = Vec::new();
    let (mut least, mut most) = (0xff_ffff, 0);
    let rate_code = [(88200, 1), (176_400, 2), (192_000, 3), (8000, 4), (16000, 5), (22050, 6), (24000, 7), (32000, 8), (44100, 9), (48000, 10), (96000, 11)]
        .iter()
        .find(|r| r.0 == rate)
        .map_or(0, |r| r.1);
    for (n, block) in samples[..frames * ch].chunks(BLOCK * ch).enumerate() {
        let len = block.len() / ch;
        let mut w = Bits { out: Vec::new(), hold: 0, count: 0 };
        w.put(0xfff8, 16);
        w.put(if len == BLOCK { 10 } else { 7 }, 4);
        w.put(rate_code, 4);
        w.put(ch as u32 - 1, 4);
        w.put(0b1000, 4); // 16 bits
        // Número do quadro, no mesmo esquema do UTF-8.
        let n = n as u32;
        if n < 0x80 {
            w.put(n, 8);
        } else {
            let more = (2..=6).find(|&m| n < 1 << (5 * m + 1)).unwrap_or(6);
            w.put(0xff00 >> more & 0xff | n >> (6 * (more - 1)), 8);
            (0..more - 1).rev().for_each(|i| w.put(0x80 | n >> (6 * i) & 0x3f, 8));
        }
        if len != BLOCK {
            w.put(len as u32 - 1, 16);
        }
        w.put(crc(&w.out, 0x07, 8).into(), 8);
        for c in 0..ch {
            let one: Vec<i32> = block.iter().skip(c).step_by(ch).map(|&v| v.into()).collect();
            subframe(&mut w, &one);
        }
        w.align();
        w.put(crc(&w.out, 0x8005, 16).into(), 16);
        (least, most) = (least.min(w.out.len() as u32), most.max(w.out.len() as u32));
        body.append(&mut w.out);
    }
    let mut w = Bits { out: b"fLaC\0\0\0\x22".to_vec(), hold: 0, count: 0 };
    w.put(BLOCK as u32, 16);
    w.put(BLOCK as u32, 16);
    w.put(if most == 0 { 0 } else { least }, 24);
    w.put(most, 24);
    w.put(rate, 20);
    w.put(ch as u32 - 1, 3);
    w.put(15, 5);
    w.put((frames as u64 >> 32) as u32, 4);
    w.put(frames as u32, 32);
    let raw: Vec<u8> = samples[..frames * ch].iter().flat_map(|s| s.to_le_bytes()).collect();
    w.out.extend(md5::Md5::digest(raw));
    w.out.extend(b"\x84\0\0\x28\x20\0\0\0");
    w.out.extend(MAKER);
    w.out.extend([0; 4]);
    w.out.append(&mut body);
    w.out
}

#[cfg(test)]
mod tests {
    #[test]
    fn volta_igual() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as i16
        };
        let tone = |i: usize| ((i as f32 * 0.05).sin() * 20000.0) as i16;
        let cases: [(u16, Vec<i16>); 6] = [
            (1, (0..700_000).map(tone).collect()),
            (2, (0..30_001).map(|i| if i % 2 == 0 { tone(i) } else { tone(i) / 3 }).collect()),
            (1, (0..9000).map(|_| noise()).collect()),
            (1, vec![-7; 5000]),
            (2, vec![i16::MIN, i16::MAX, i16::MAX, i16::MIN, 0, 1]),
            (1, vec![5]),
        ];
        for (channels, samples) in cases {
            let whole = samples.len() / usize::from(channels) * usize::from(channels);
            let file = super::encode(48000, channels, &samples);
            // O mesmo começo dos sons do jogo: blocos de 1024 e o som a partir do byte 86.
            assert_eq!((&file[8..12], &file[86..88]), (&[4, 0, 4, 0][..], &[0xff, 0xf8][..]));
            let crate::audio::Audio::Pcm(p) = crate::audio::decode(&file).unwrap() else { panic!() };
            assert_eq!((p.rate, p.channels), (48000, channels));
            assert!(p.samples == samples[..whole], "{channels} canais, {} amostras", samples.len());
        }
    }
}
