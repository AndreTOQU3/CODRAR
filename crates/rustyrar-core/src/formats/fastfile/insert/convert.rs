//! As imagens de um material levadas de um jogo para outro. As cores são iguais nos três. O relevo e o brilho mudam
//! de lugar dentro da imagem: as contas daqui saíram de imagens iguais que os jogos têm em comum.
use super::*;
use codrar_formats::image::Image;

/// O código do formato de uma imagem de relevo.
pub(super) fn bump_code(to: ff::Game) -> u8 {
    if to == ff::Game::BlackOps2 { 0xe } else { 0xd }
}

/// O relevo tem duas medidas. O BO2 as guarda no vermelho e no verde, e os outros, na transparência e no verde.
pub(super) fn bump(i: &Image, to: ff::Game) -> Image {
    let sheer = !i.label.contains("BC5") && i.rgba.chunks_exact(4).any(|p| p[3] != i.rgba[3]);
    let rgba = i
        .rgba
        .chunks_exact(4)
        .flat_map(|p| {
            let (x, y) = (if sheer { p[3] } else { p[0] }, p[1]);
            if to == ff::Game::BlackOps2 { [x, y, 255, 255] } else { [y, y, y, x] }
        })
        .collect();
    Image { rgba, ..blank(i) }
}

/// Quanto do polimento cada jogo guarda na transparência da imagem do brilho. No BO1, o número maior é o mais fosco.
const POLISH: [f32; 2] = [0.93, 0.42];

pub(super) fn shine(i: &Image, from: ff::Game, to: ff::Game) -> Image {
    let turn: Vec<u8> = (0..=255u8)
        .map(|a| {
            let a = f32::from(a);
            let polish = match from {
                ff::Game::WorldAtWar => a,
                ff::Game::BlackOps => (255.0 - a) / POLISH[0],
                ff::Game::BlackOps2 => a / POLISH[1],
            }
            .min(255.0);
            match to {
                ff::Game::WorldAtWar => polish,
                ff::Game::BlackOps => 255.0 - polish * POLISH[0],
                ff::Game::BlackOps2 => polish * POLISH[1],
            }
            .round() as u8
        })
        .collect();
    let rgba = i.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], if from == to { p[3] } else { turn[usize::from(p[3])] }]).collect();
    Image { rgba, ..blank(i) }
}

fn blank(i: &Image) -> Image {
    Image { width: i.width, height: i.height, rgba: vec![], label: String::new() }
}

/// Uma imagem pronta para o jogo, com os lados que ele aceita.
pub(super) fn ready(i: Image, version: u8, code: u8) -> Result<Vec<u8>, RustyRarError> {
    let like = [&[b'I', b'W', b'i', version, code][..], &[0; 64]].concat();
    // Os jogos pedem lados que são potências de 2, e texturas maiores que 2048 pesam demais.
    let side = |n: usize| (n as u32).next_power_of_two().clamp(4, 2048);
    let to = (side(i.width), side(i.height));
    let i = if to == (i.width as u32, i.height as u32) {
        i
    } else {
        let (w, h) = (i.width as u32, i.height as u32);
        let from = image::RgbaImage::from_raw(w, h, i.rgba).ok_or_else(|| RustyRarError::Other(tr("Uma textura do modelo está incompleta.", "A texture of the model is incomplete.").into()))?;
        Image { width: to.0 as usize, height: to.1 as usize, rgba: image::imageops::resize(&from, to.0, to.1, image::imageops::FilterType::Lanczos3).into_raw(), label: String::new() }
    };
    Ok(codrar_formats::iwi::encode(&i, version, Some(&like))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff::Game::*;

    fn dots(all: &[[u8; 4]]) -> Image {
        Image { width: all.len(), height: 1, rgba: all.concat(), label: "IWI v13 · DXT5".into() }
    }

    #[test]
    fn o_relevo_muda_de_lugar() {
        let old = dots(&[[90, 90, 90, 200], [128, 128, 128, 127]]);
        let two = bump(&old, BlackOps2);
        assert_eq!((&two.rgba[..2], &two.rgba[4..6]), (&[200, 90][..], &[127, 128][..]));
        let back = Image { label: "IWI v27 · BC5 / DXN".into(), ..two };
        assert_eq!(bump(&back, WorldAtWar).rgba, old.rgba);
    }

    #[test]
    fn o_brilho_segue_as_imagens_iguais() {
        // Medidos nas imagens que o BO1 e o BO2, e o WaW e o BO1, têm em comum.
        for (from, to, pairs) in [(BlackOps, BlackOps2, [(248u8, 2u8), (216, 16), (168, 38), (120, 58)]), (WorldAtWar, BlackOps2, [(8, 1), (40, 13), (88, 35), (136, 58)]), (WorldAtWar, BlackOps, [(8, 250), (40, 220), (88, 175), (136, 125)])] {
            for (a, b) in pairs {
                let new = shine(&dots(&[[10, 20, 30, a]]), from, to).rgba;
                assert_eq!(new[..3], [10, 20, 30]);
                assert!(new[3].abs_diff(b) <= 5, "{from:?} {to:?} {a}: {} e não {b}", new[3]);
            }
        }
        let old = dots(&[[1, 2, 3, 100], [1, 2, 3, 60]]);
        let there = shine(&old, WorldAtWar, BlackOps2);
        assert!(shine(&there, BlackOps2, WorldAtWar).rgba.iter().zip(&old.rgba).all(|(a, b)| a.abs_diff(*b) <= 2));
    }
}
