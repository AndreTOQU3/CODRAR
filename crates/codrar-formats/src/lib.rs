//! Leitores dos pacotes, texturas e sons de WaW (T4), BO1 (T5) e BO2 (T6) para PC.
use crate::lang::tr;
pub mod anim;
pub mod audio;
pub mod fastfile;
mod flac;
pub mod image;
pub mod ipak;
pub mod iwi;
pub mod lang;
pub mod lzo;
mod menu;
pub mod mesh;
pub mod names;
mod schema;
pub mod sound;
pub mod soundbank;
pub mod text;
mod wavelet;
mod wma;
pub mod zone;

/// Maior entrada aberta de uma vez na memória.
pub const MAX_ENTRY: u64 = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Invalid(String),
}
pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Invalid(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

pub(crate) fn bad<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(message.into()))
}
pub(crate) fn ensure(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { bad(message) }
}
/// Recorte com verificação de limites.
pub(crate) fn slice(b: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    match at.checked_add(len).and_then(|end| b.get(at..end)) {
        Some(s) => Ok(s),
        None => bad(tr("Dados truncados", "Truncated data")),
    }
}
pub(crate) fn u16le(b: &[u8], at: usize) -> Result<u16> {
    let s = slice(b, at, 2)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}
pub(crate) fn u32le(b: &[u8], at: usize) -> Result<u32> {
    let s = slice(b, at, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
pub(crate) fn u64le(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(u32le(b, at)?) | (u64::from(u32le(b, at + 4)?) << 32))
}
/// Lê um trecho do arquivo sem carregar o restante.
pub(crate) fn read_at(f: &mut std::fs::File, off: u64, len: u64) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    ensure(len <= MAX_ENTRY, tr("Entrada grande demais", "Entry is too large"))?;
    let total = f.metadata()?.len();
    ensure(off.checked_add(len).is_some_and(|end| end <= total), tr("Arquivo truncado", "Truncated file"))?;
    f.seek(SeekFrom::Start(off))?;
    let mut out = vec![0; len as usize];
    f.read_exact(&mut out)?;
    Ok(out)
}
