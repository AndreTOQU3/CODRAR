//! Grava IWI (WaW v6, BO1 v13, BO2 v27) a partir de pixels RGBA.
use crate::image::{self, Image, Px};
use crate::lang::tr;
use crate::t;
use crate::*;

/// Versão de um IWI, se for um.
pub fn version(b: &[u8]) -> Option<u8> {
    b.strip_prefix(b"IWi").and_then(|r| r.first().copied())
}

/// Monta um IWI. Com `like`, o novo usa o formato de pixels e as marcas da imagem que ele substitui.
/// Sem ela, os pixels ficam sem compressão.
pub fn encode(img: &Image, version: u8, like: Option<&[u8]>) -> Result<Vec<u8>> {
    let (w, h) = (img.width, img.height);
    ensure(w > 0 && h > 0 && w <= 8192 && h <= 8192, tr("A imagem passa do limite de 8192 × 8192", "The image is over the 8192 × 8192 limit"))?;
    let header = match version {
        6 => 28,
        13 => 48,
        27 => 64,
        v => return bad(t!("IWI versão {v} não suportada", "IWI version {v} is not supported")),
    };
    let like = like.filter(|b| self::version(b) == Some(version) && b.len() > header);
    let (mut px, mut code, mut flags, mut mips) = (Px::Bgra, 1, 0, w.is_power_of_two() && h.is_power_of_two());
    if let Some(b) = like {
        flags = b[5];
        ensure(flags & 12 == 0, tr("Esta imagem é um cubemap ou um volume. Insira um .iwi pronto no lugar dela", "This image is a cubemap or a volume. Insert a finished .iwi in its place"))?;
        mips = flags & 2 == 0;
        (px, code) = match b[4] {
            2 => (Px::Bgr, 2),
            3 | 8 => (Px::La, 3),
            4 | 9 => (Px::L, 4),
            5 | 10 => (Px::A, 5),
            0xb => (Px::Bc(1), 0xb),
            0xc => (Px::Bc(2), 0xc),
            0xd => (Px::Bc(3), 0xd),
            0xe => (Px::Bc(5), 0xe),
            _ => (px, code),
        };
        // A placa de vídeo só aceita blocos inteiros no tamanho maior.
        if matches!(px, Px::Bc(_)) && (w % 4 != 0 || h % 4 != 0) {
            (px, code) = (Px::Bgra, 1);
        }
    }
    flags = if mips { flags & !2 } else { flags | 2 };

    let mut levels = vec![to_px(px, &img.rgba, w, h)];
    let (mut rgba, mut mw, mut mh) = (img.rgba.clone(), w, h);
    while mips && (mw > 1 || mh > 1) {
        rgba = half_size(&rgba, mw, mh);
        (mw, mh) = ((mw / 2).max(1), (mh / 2).max(1));
        levels.push(to_px(px, &rgba, mw, mh));
    }

    let mut out = like.map_or_else(|| vec![0; header], |b| b[..header].to_vec());
    out[..4].copy_from_slice(&[b'I', b'W', b'i', version]);
    (out[4], out[5]) = (code, flags);
    for (at, v) in [(6, w), (8, h), (10, 1)] {
        out[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    // Tamanho do arquivo até cada nível, para o jogo poder parar antes do maior.
    let table = if version == 6 { 12 } else { header - 32 };
    for slot in 0..(header - table) / 4 {
        let from = slot.min(levels.len() - 1);
        let size = header + levels[from..].iter().map(Vec::len).sum::<usize>();
        out[table + slot * 4..][..4].copy_from_slice(&(size as u32).to_le_bytes());
    }
    levels.iter().rev().for_each(|l| out.extend_from_slice(l));
    Ok(out)
}

/// O arquivo pronto para o jogo pedido. Um IWI da versão certa entra como está.
pub fn convert(data: &[u8], version: u8, like: Option<&[u8]>) -> Result<Vec<u8>> {
    let img = image::decode(data)?;
    if self::version(data) == Some(version) { Ok(data.to_vec()) } else { encode(&img, version, like) }
}

/// Metade do tamanho, com a média de cada quatro pixels.
fn half_size(rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (x1, y1) = ((x * 2 + 1).min(w - 1), (y * 2 + 1).min(h - 1));
            let at = [(x * 2, y * 2), (x1, y * 2), (x * 2, y1), (x1, y1)].map(|(x, y)| (y.min(h - 1) * w + x.min(w - 1)) * 4);
            out.extend((0..4).map(|c| ((at.iter().map(|&a| u32::from(rgba[a + c])).sum::<u32>() + 2) / 4) as u8));
        }
    }
    out
}

fn to_px(px: Px, rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let luma = |p: &[u8]| ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29 + 128) >> 8) as u8;
    let four = |v: u8| ((u16::from(v) + 8) / 17) as u8;
    let mut out = Vec::with_capacity(px.size(w, h));
    if let Px::Bc(kind) = px {
        for by in (0..h).step_by(4) {
            for bx in (0..w).step_by(4) {
                let tile: [[u8; 4]; 16] = std::array::from_fn(|i| {
                    let at = ((by + i / 4).min(h - 1) * w + (bx + i % 4).min(w - 1)) * 4;
                    [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
                });
                match kind {
                    1 => out.extend(color_block(&tile, tile.iter().any(|p| p[3] < 128))),
                    2 => {
                        out.extend((0..8).map(|i| four(tile[i * 2][3]) | four(tile[i * 2 + 1][3]) << 4));
                        out.extend(color_block(&tile, false));
                    }
                    3 => {
                        out.extend(alpha_block(tile.map(|p| p[3])));
                        out.extend(color_block(&tile, false));
                    }
                    _ => {
                        out.extend(alpha_block(tile.map(|p| p[0])));
                        out.extend(alpha_block(tile.map(|p| p[1])));
                    }
                }
            }
        }
        return out;
    }
    for p in rgba.chunks_exact(4) {
        match px {
            Px::Bgr => out.extend([p[2], p[1], p[0]]),
            Px::La => out.extend([luma(p), p[3]]),
            Px::L => out.push(luma(p)),
            Px::A => out.push(p[3]),
            _ => out.extend([p[2], p[1], p[0], p[3]]),
        }
    }
    out
}

fn alpha_block(v: [u8; 16]) -> [u8; 8] {
    let (low, high) = (v.iter().copied().min().unwrap_or(0), v.iter().copied().max().unwrap_or(0));
    let mut out = [0; 8];
    (out[0], out[1]) = (high, low);
    if high > low {
        // Oito índices seguidos mostram a paleta que o decodificador vai usar.
        out[2..5].copy_from_slice(&[0x88, 0xc6, 0xfa]);
        let pal = image::bc_alpha(&out);
        let nearest = |v: u8| (0..8u64).min_by_key(|&k| pal[k as usize].abs_diff(v)).unwrap_or(0);
        let bits = v.iter().rev().fold(0u64, |b, &v| b << 3 | nearest(v));
        out[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
    }
    out
}

/// Bloco de cor do DXT. `punch` usa a variante com pixels transparentes, que só o DXT1 tem.
fn color_block(tile: &[[u8; 4]; 16], punch: bool) -> [u8; 8] {
    let pixels: Vec<[f32; 3]> = tile.iter().filter(|p| !punch || p[3] >= 128).map(|p| [p[0], p[1], p[2]].map(f32::from)).collect();
    let mut best = ([0u8; 8], u32::MAX);
    let mut attempt = |a: [f32; 3], z: [f32; 3]| {
        let pack = |c: [f32; 3]| {
            let q = |v: f32, max: f32| (v.clamp(0.0, 255.0) / 255.0 * max).round() as u16;
            q(c[0], 31.0) << 11 | q(c[1], 63.0) << 5 | q(c[2], 31.0)
        };
        let (mut c0, mut c1) = (pack(a), pack(z));
        // A ordem das duas cores é o que diz se o bloco tem transparência.
        if (c0 > c1) == punch {
            (c0, c1) = (c1, c0);
        }
        let mut out = [0; 8];
        out[..2].copy_from_slice(&c0.to_le_bytes());
        out[2..4].copy_from_slice(&c1.to_le_bytes());
        // Quatro índices seguidos mostram a paleta que o decodificador vai usar.
        out[4] = 0b1110_0100;
        let pal = image::bc_color(&out, true);
        let (mut bits, mut error) = (0u32, 0);
        for (i, p) in tile.iter().enumerate() {
            let k = if punch && p[3] < 128 {
                3
            } else {
                let far = |k: &usize| (0..3).map(|c| u32::from(pal[*k][c].abs_diff(p[c])).pow(2)).sum::<u32>();
                let last = if c0 > c1 { 4 } else { 3 };
                let k = (0..last).min_by_key(far).unwrap_or(0);
                error += far(&k);
                k
            };
            bits |= (k as u32) << (2 * i);
        }
        out[4..].copy_from_slice(&bits.to_le_bytes());
        if error < best.1 {
            best = (out, error);
        }
        bits
    };
    if pixels.is_empty() {
        attempt([0.0; 3], [0.0; 3]);
        return best.0;
    }
    // Eixo em que as cores do bloco mais variam.
    let n = pixels.len() as f32;
    let mean: [f32; 3] = std::array::from_fn(|c| pixels.iter().map(|p| p[c]).sum::<f32>() / n);
    let cov: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| pixels.iter().map(|p| (p[i] - mean[i]) * (p[j] - mean[j])).sum()));
    let mut axis = [1.0f32, 1.0, 1.0];
    for _ in 0..6 {
        let next: [f32; 3] = std::array::from_fn(|i| (0..3).map(|j| cov[i][j] * axis[j]).sum());
        let size = next.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if size < 1e-3 {
            break;
        }
        axis = next.map(|v| v / size);
    }
    let along = |p: &[f32; 3]| (0..3).map(|c| (p[c] - mean[c]) * axis[c]).sum::<f32>();
    let ends = pixels.iter().fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(along(p)), hi.max(along(p))));
    let length = axis.iter().map(|v| v * v).sum::<f32>();
    let point = |t: f32| std::array::from_fn(|c| mean[c] + axis[c] * t / length);
    let bits = attempt(point(ends.1), point(ends.0));
    if punch || ends.0 == ends.1 {
        return best.0;
    }
    // Com os índices escolhidos, acha as duas cores que dão o menor erro.
    let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0.0, 0.0, 0.0, [0.0f32; 3], [0.0f32; 3]);
    for (i, p) in tile.iter().enumerate() {
        let a = [1.0, 0.0, 2.0 / 3.0, 1.0 / 3.0][(bits >> (2 * i)) as usize & 3];
        let b = 1.0 - a;
        (aa, ab, bb) = (aa + a * a, ab + a * b, bb + b * b);
        for c in 0..3 {
            ax[c] += a * f32::from(p[c]);
            bx[c] += b * f32::from(p[c]);
        }
    }
    let det: f32 = aa * bb - ab * ab;
    if det.abs() > 1e-4 {
        attempt(std::array::from_fn(|c| (ax[c] * bb - bx[c] * ab) / det), std::array::from_fn(|c| (bx[c] * aa - ax[c] * ab) / det));
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Image {
        let rgba = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, if i % w < w / 2 { 255 } else { 40 + i as u8 % 7 }]).collect();
        Image { width: w, height: h, rgba, label: String::new() }
    }

    #[test]
    fn sem_compressao_volta_igual() {
        for version in [6, 13, 27] {
            for (w, h) in [(64, 32), (1, 1), (30, 17)] {
                let img = picture(w, h);
                let file = encode(&img, version, None).unwrap();
                let back = image::decode(&file).unwrap();
                assert_eq!((back.width, back.height), (w, h));
                assert!(back.rgba == img.rgba, "v{version} {w}x{h}");
                // O primeiro tamanho da tabela é o do arquivo inteiro.
                let table = if version == 6 { 12 } else { if version == 13 { 16 } else { 32 } };
                assert_eq!(u32le(&file, table).unwrap() as usize, file.len());
                assert_eq!(convert(&file, version, None).unwrap(), file);
            }
        }
    }

    #[test]
    fn mantem_o_formato_da_imagem_substituida() {
        let img = picture(64, 64);
        // Formato, canais comparados e maior erro médio aceito.
        for (format, channels, limit) in [(0xb, 0..3, 6.0), (0xc, 0..4, 6.0), (0xd, 0..4, 4.0), (0xe, 0..2, 1.0), (2, 0..3, 0.0), (5, 3..4, 0.0)] {
            let mut like = encode(&img, 13, None).unwrap();
            (like[4], like[5]) = (format, 0xc0);
            let file = encode(&img, 13, Some(&like)).unwrap();
            assert_eq!((file[4], file[5]), (format, 0xc0));
            let back = image::decode(&file).unwrap();
            // No DXT1 os pixels transparentes perdem a cor.
            let seen = |i: usize| format != 0xb || i % 64 < 32;
            let error: Vec<f64> = (0..64 * 64).filter(|&i| seen(i)).flat_map(|i| channels.clone().map(move |c| i * 4 + c)).map(|a| f64::from(back.rgba[a].abs_diff(img.rgba[a]))).collect();
            let mean = error.iter().sum::<f64>() / error.len() as f64;
            assert!(mean <= limit, "formato {format}: erro médio {mean}");
        }
        let mut cube = encode(&img, 27, None).unwrap();
        cube[5] |= 4;
        assert!(encode(&img, 27, Some(&cube)).is_err());
    }
}
