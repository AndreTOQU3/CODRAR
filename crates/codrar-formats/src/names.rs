//! Nomes originais de texturas e sons do BO2, que os IPAK e SAB guardam só como hash.
use std::{collections::HashMap, io::Read, sync::LazyLock};

struct Names {
    images: HashMap<u32, String>,
    sounds: HashMap<u32, String>,
}

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    let mut text = String::new();
    // Arquivo gerado junto com o projeto, sempre válido.
    let _ = flate2::read::GzDecoder::new(&include_bytes!("../data/names_t6.txt.gz")[..]).read_to_string(&mut text);
    let mut n = Names { images: HashMap::new(), sounds: HashMap::new() };
    for line in text.lines() {
        if let Some(s) = line.strip_prefix('i') {
            n.images.insert(crate::ipak::name_hash(s), s.to_owned());
        } else if let Some(s) = line.strip_prefix('s') {
            // raw\english\sound\vox\a_01.SN65.pc.snd -> english/sound/vox/a_01
            let short = s.trim_start_matches("raw\\");
            let short = short.split_once(".pc.snd").map_or(short, |x| x.0);
            let short = short.rsplit_once('.').filter(|x| x.1.len() <= 5).map_or(short, |x| x.0);
            n.sounds.insert(code(s), short.replace('\\', "/"));
        }
    }
    n
});

/// Hash que o BO2 usa para nomes de sons, de FastFiles e de chaves.
pub fn code(s: &str) -> u32 {
    s.bytes()
        .fold(0x1505u32, |h, c| h.wrapping_mul(0x1003f).wrapping_add(c.to_ascii_lowercase().into()))
        .max(1)
}

pub fn image(hash: u32) -> Option<&'static str> {
    NAMES.images.get(&hash).map(String::as_str)
}
pub fn sound(hash: u32) -> Option<&'static str> {
    NAMES.sounds.get(&hash).map(String::as_str)
}
