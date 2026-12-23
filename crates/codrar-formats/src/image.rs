//! Texturas IWI (WaW v6, BO1 v13, BO2 v27) e DDS, convertidas para RGBA de 8 bits.
use crate::lang::tr;
use crate::t;
use crate::*;

#[derive(Debug, Clone)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Px {
    Bgra,
    Rgba,
    Bgr,
    La,
    L,
    A,
    Rgb565,
    Rg16,
    Rgba16f,
    Bc(u8),
}

impl Px {
    pub(crate) fn size(self, w: usize, h: usize) -> usize {
        let blocks = w.div_ceil(4) * h.div_ceil(4);
        match self {
            Self::Bc(1 | 4) => blocks * 8,
            Self::Bc(_) => blocks * 16,
            Self::Bgra | Self::Rgba | Self::Rg16 => w * h * 4,
            Self::Bgr => w * h * 3,
            Self::La | Self::Rgb565 => w * h * 2,
            Self::L | Self::A => w * h,
            Self::Rgba16f => w * h * 8,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Bgra => "BGRA8",
            Self::Rgba => "RGBA8",
            Self::Bgr => "BGR8",
            Self::La => "LA8",
            Self::L => "L8",
            Self::A => "A8",
            Self::Rgb565 => "RGB565",
            Self::Rg16 => "RG16",
            Self::Rgba16f => "RGBA16F",
            Self::Bc(1) => "DXT1",
            Self::Bc(2) => "DXT3",
            Self::Bc(3) => "DXT5",
            Self::Bc(4) => "BC4",
            Self::Bc(_) => "BC5 / DXN",
        }
    }
}

pub fn is_image(b: &[u8]) -> bool {
    b.starts_with(b"IWi") || b.starts_with(b"DDS ")
}

pub fn decode(b: &[u8]) -> Result<Image> {
    if b.starts_with(b"IWi") { iwi(b) } else { dds(b) }
}

fn check_size(w: usize, h: usize) -> Result<()> {
    ensure(w > 0 && h > 0 && w <= 16384 && h <= 16384 && w * h <= 1 << 26, tr("Dimensões de imagem inválidas", "Invalid image size"))
}

fn iwi(b: &[u8]) -> Result<Image> {
    let version = slice(b, 0, 4)?[3];
    let (header, sizes) = match version {
        6 => (28, 12),
        13 => (48, 16),
        27 => (64, 32),
        v => return bad(t!("IWI versão {v} não suportada", "IWI version {v} is not supported")),
    };
    slice(b, 0, header)?;
    let (format, flags) = (b[4], b[5]);
    let (w, h) = (usize::from(u16le(b, 6)?), usize::from(u16le(b, 8)?));
    let depth = usize::from(u16le(b, 10)?).max(1);
    check_size(w, h)?;
    let faces = if flags & 4 != 0 { 6 } else { 1 };
    let volume = flags & 8 != 0;
    let note = if faces == 6 {
        " · cubemap (+X)".to_owned()
    } else if volume {
        t!(" · volume com {depth} camadas (1ª)", " · volume with {depth} layers (1st)")
    } else {
        String::new()
    };

    let (px, data, kind) = if (6..=10).contains(&format) {
        ensure(!volume && w.is_power_of_two() && h.is_power_of_two(), tr("IWI wavelet inválido", "Invalid wavelet IWI"))?;
        let ch = match format {
            6 => 4,
            7 => 3,
            8 => 2,
            _ => 1,
        };
        let bpp = if ch == 3 { 4 } else { ch };
        let mut r = wavelet::Reader::new(&b[header..]);
        let mut levels = vec![Vec::new(); faces];
        let top = if flags & 2 != 0 { 0 } else { w.max(h).ilog2() };
        for m in (0..=top).rev() {
            for prev in &mut levels {
                *prev = wavelet::level(prev, (w >> m).max(1), (h >> m).max(1), ch, bpp, &mut r)?;
            }
        }
        let px = match format {
            6 | 7 => Px::Bgra,
            8 => Px::La,
            9 => Px::L,
            _ => Px::A,
        };
        (px, levels.swap_remove(0), "wavelet ")
    } else {
        let px = match format {
            1 => Px::Bgra,
            2 => Px::Bgr,
            3 => Px::La,
            4 => Px::L,
            5 => Px::A,
            0xb => Px::Bc(1),
            0xc => Px::Bc(2),
            0xd => Px::Bc(3),
            0xe => Px::Bc(5),
            0xf => Px::Rgb565,
            0x13 => Px::Rgba16f,
            f => return bad(t!("Formato IWI {f} não suportado", "IWI format {f} is not supported")),
        };
        // Os níveis vão do menor para o maior, e o maior fecha o arquivo.
        let declared = u32le(b, sizes)? as usize;
        let end = if declared > header && declared <= b.len() { declared } else { b.len() };
        let all = px.size(w, h) * faces * if volume { depth } else { 1 };
        ensure(end >= header + all, tr("IWI incompleto", "Incomplete IWI"))?;
        (px, b[end - all..end - all + px.size(w, h)].to_vec(), "")
    };
    Ok(Image {
        width: w,
        height: h,
        rgba: to_rgba(px, &data, w, h),
        label: format!("IWI v{version} · {kind}{}{note}", px.name()),
    })
}

/// Monta um DDS com os pixels guardados no FF. `format` é o número do Direct3D 9 (WaW e BO1) ou o
/// DXGI (BO2). `None` para formatos que não existem em DDS.
pub(crate) fn to_dds(format: u32, dxgi: bool, (w, h): (u32, u32), cube: bool, data: &[u8]) -> Option<Vec<u8>> {
    // Marcas, código de quatro letras, bits por pixel e máscaras de vermelho, verde, azul e alfa.
    let (flags, code, bits, masks) = match (dxgi, format) {
        (true, _) => (4, u32::from_le_bytes(*b"DX10"), 0, [0; 4]),
        (_, 21) => (0x41, 0, 32, [0xff_0000, 0xff00, 0xff, 0xff00_0000]),
        (_, 22) => (0x40, 0, 32, [0xff_0000, 0xff00, 0xff, 0]),
        (_, 23) => (0x40, 0, 16, [0xf800, 0x7e0, 0x1f, 0]),
        (_, 28) => (2, 0, 8, [0, 0, 0, 0xff]),
        (_, 34) => (0x40, 0, 32, [0xffff, 0xffff_0000, 0, 0]),
        (_, 50) => (0x2_0000, 0, 8, [0xff, 0, 0, 0]),
        (_, 51) => (0x2_0001, 0, 16, [0xff, 0, 0, 0xff00]),
        (_, 113) => (4, 113, 0, [0; 4]),
        (_, f) if f.to_le_bytes().iter().all(u8::is_ascii_alphanumeric) => (4, f, 0, [0; 4]),
        _ => return None,
    };
    let mut out = Vec::with_capacity(data.len() + 148);
    out.extend_from_slice(b"DDS ");
    let mut head = [0u32; 31];
    (head[0], head[1], head[2], head[3]) = (124, 0x1007, h, w);
    (head[18], head[19], head[20], head[21]) = (32, flags, code, bits);
    head[22..26].copy_from_slice(&masks);
    head[26] = 0x1000;
    if cube {
        (head[26], head[27]) = (0x1008, 0xfe00);
    }
    head.iter().for_each(|v| out.extend(v.to_le_bytes()));
    if dxgi {
        [format, 3, if cube { 4 } else { 0 }, 1, 0].iter().for_each(|v: &u32| out.extend(v.to_le_bytes()));
    }
    out.extend_from_slice(data);
    Some(out)
}

fn dds(b: &[u8]) -> Result<Image> {
    ensure(b.len() >= 128 && b.starts_with(b"DDS ") && u32le(b, 4)? == 124, tr("DDS inválido", "Invalid DDS"))?;
    let (h, w) = (u32le(b, 12)? as usize, u32le(b, 16)? as usize);
    check_size(w, h)?;
    let mut start = 128;
    let (flags, bits, r, g, a) = (u32le(b, 80)?, u32le(b, 88)?, u32le(b, 92)?, u32le(b, 96)?, u32le(b, 104)?);
    let px = if flags & 4 != 0 {
        match &b[84..88] {
            b"DXT1" => Px::Bc(1),
            b"DXT2" | b"DXT3" => Px::Bc(2),
            b"DXT4" | b"DXT5" => Px::Bc(3),
            b"ATI1" | b"BC4U" => Px::Bc(4),
            b"ATI2" | b"BC5U" => Px::Bc(5),
            b"\x71\0\0\0" => Px::Rgba16f,
            b"DX10" => {
                start = 148;
                match u32le(b, 128)? {
                    10 => Px::Rgba16f,
                    28 | 29 => Px::Rgba,
                    35 => Px::Rg16,
                    61 => Px::L,
                    65 => Px::A,
                    70..=72 => Px::Bc(1),
                    73..=75 => Px::Bc(2),
                    76..=78 => Px::Bc(3),
                    79 | 80 => Px::Bc(4),
                    82 | 83 => Px::Bc(5),
                    85 => Px::Rgb565,
                    87 | 91 => Px::Bgra,
                    f => return bad(t!("DDS com formato DXGI {f} não suportado", "DDS with DXGI format {f} is not supported")),
                }
            }
            _ => return bad(tr("Compressão DDS não suportada", "DDS compression is not supported")),
        }
    } else {
        match (bits, r) {
            (32, 0xff_0000) => Px::Bgra,
            (32, 0xff) => Px::Rgba,
            (32, 0xffff) => Px::Rg16,
            (24, 0xff_0000) => Px::Bgr,
            (16, 0xf800) if g == 0x7e0 => Px::Rgb565,
            (16, 0xff) => Px::La,
            (8, 0) => Px::A,
            (8, _) => Px::L,
            _ => return bad(tr("Pixels DDS não suportados", "DDS pixels are not supported")),
        }
    };
    let data = slice(b, start, px.size(w, h))?;
    let mut rgba = to_rgba(px, data, w, h);
    if flags & 4 == 0 && bits == 32 && a == 0 {
        rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Ok(Image { width: w, height: h, rgba, label: format!("DDS · {}", px.name()) })
}

fn half(v: u16) -> u8 {
    let (exp, frac) = (i32::from(v >> 10 & 31), f32::from(v & 1023) / 1024.0);
    if v & 0x8000 != 0 {
        return 0;
    }
    let f = if exp == 0 { frac * 2f32.powi(-14) } else { (1.0 + frac) * 2f32.powi(exp - 15) };
    (f.min(1.0) * 255.0 + 0.5) as u8
}

fn rgb565(v: u16) -> [u8; 3] {
    let (r, g, b) = (u32::from(v >> 11), u32::from(v >> 5 & 63), u32::from(v & 31));
    [(r * 255 / 31) as u8, (g * 255 / 63) as u8, (b * 255 / 31) as u8]
}

/// `data` já tem o tamanho exato de `px.size(w, h)`.
fn to_rgba(px: Px, data: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![255u8; w * h * 4];
    let word = |s: &[u8], i: usize| u16::from_le_bytes([s[i], s[i + 1]]);
    if let Px::Bc(kind) = px {
        let step = if matches!(kind, 1 | 4) { 8 } else { 16 };
        for (i, block) in data.chunks_exact(step).enumerate() {
            let (bx, by) = (i % w.div_ceil(4) * 4, i / w.div_ceil(4) * 4);
            let tile = bc(kind, block);
            for (k, p) in tile.iter().enumerate() {
                let (x, y) = (bx + k % 4, by + k / 4);
                if x < w && y < h {
                    out[(y * w + x) * 4..][..4].copy_from_slice(p);
                }
            }
        }
        return out;
    }
    let step = px.size(1, 1);
    for (d, s) in out.chunks_exact_mut(4).zip(data.chunks_exact(step)) {
        let v = match px {
            Px::Bgra => [s[2], s[1], s[0], s[3]],
            Px::Rgba => [s[0], s[1], s[2], s[3]],
            Px::Bgr => [s[2], s[1], s[0], 255],
            Px::La => [s[0], s[0], s[0], s[1]],
            Px::L => [s[0], s[0], s[0], 255],
            Px::A => [255, 255, 255, s[0]],
            Px::Rgb565 => {
                let c = rgb565(word(s, 0));
                [c[0], c[1], c[2], 255]
            }
            Px::Rg16 => [s[1], s[3], 0, 255],
            _ => [half(word(s, 0)), half(word(s, 2)), half(word(s, 4)), half(word(s, 6))],
        };
        d.copy_from_slice(&v);
    }
    out
}

pub(crate) fn bc_color(b: &[u8], punch: bool) -> [[u8; 4]; 16] {
    let (c0, c1) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let (a, z) = (rgb565(c0), rgb565(c1));
    let mix = |p: u32, q: u32, d: u32| {
        let f = |i: usize| ((u32::from(a[i]) * p + u32::from(z[i]) * q) / d) as u8;
        [f(0), f(1), f(2), 255]
    };
    let pal = if c0 > c1 || !punch {
        [mix(1, 0, 1), mix(0, 1, 1), mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [mix(1, 0, 1), mix(0, 1, 1), mix(1, 1, 2), [0; 4]]
    };
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    std::array::from_fn(|i| pal[(bits >> (2 * i)) as usize & 3])
}

pub(crate) fn bc_alpha(b: &[u8]) -> [u8; 16] {
    let (a, z) = (u32::from(b[0]), u32::from(b[1]));
    let pal: [u8; 8] = std::array::from_fn(|i| {
        let k = i as u32;
        (match (i, a > z) {
            (0, _) => a,
            (1, _) => z,
            (_, true) => ((8 - k) * a + (k - 1) * z) / 7,
            (6, false) => 0,
            (7, false) => 255,
            (_, false) => ((6 - k) * a + (k - 1) * z) / 5,
        }) as u8
    });
    let bits = b[2..8].iter().rev().fold(0u64, |v, &x| v << 8 | u64::from(x));
    std::array::from_fn(|i| pal[(bits >> (3 * i)) as usize & 7])
}

fn bc(kind: u8, b: &[u8]) -> [[u8; 4]; 16] {
    match kind {
        1 => bc_color(b, true),
        2 => {
            let mut t = bc_color(&b[8..], false);
            for (i, p) in t.iter_mut().enumerate() {
                p[3] = (b[i / 2] >> (4 * (i % 2)) & 15) * 17;
            }
            t
        }
        3 => {
            let (mut t, a) = (bc_color(&b[8..], false), bc_alpha(b));
            t.iter_mut().zip(a).for_each(|(p, a)| p[3] = a);
            t
        }
        4 => bc_alpha(b).map(|v| [v, v, v, 255]),
        _ => {
            // Normal map: o Z é reconstruído para a prévia.
            let (r, g) = (bc_alpha(b), bc_alpha(&b[8..]));
            std::array::from_fn(|i| {
                let (x, y) = (f32::from(r[i]) / 127.5 - 1.0, f32::from(g[i]) / 127.5 - 1.0);
                let z = (1.0 - x * x - y * y).max(0.0).sqrt();
                [r[i], g[i], (z * 127.5 + 127.5) as u8, 255]
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dds_montado_volta_igual() {
        // Vermelho puro em cada formato guardado sem compressão.
        for (format, pixel, expected) in [
            (21, &[0u8, 0, 255, 128][..], [255, 0, 0, 128]),
            (22, &[0, 0, 255, 0], [255, 0, 0, 255]),
            (23, &[0, 0xf8], [255, 0, 0, 255]),
            (34, &[0, 255, 0, 128], [255, 128, 0, 255]),
            (50, &[77], [77, 77, 77, 255]),
            (51, &[77, 9], [77, 77, 77, 9]),
        ] {
            let image = decode(&to_dds(format, false, (8, 4), false, &pixel.repeat(32)).unwrap()).unwrap();
            assert_eq!((image.width, image.height), (8, 4), "{format}");
            assert_eq!(image.rgba[..4], expected, "{format}");
        }
        let image = decode(&to_dds(28, true, (8, 4), false, &[1, 2, 3, 4].repeat(32)).unwrap()).unwrap();
        assert_eq!(image.rgba[..4], [1, 2, 3, 4]);
        // Pixels faltando não viram imagem.
        assert!(decode(&to_dds(21, false, (8, 4), false, &[0; 8]).unwrap()).is_err());
    }
}
