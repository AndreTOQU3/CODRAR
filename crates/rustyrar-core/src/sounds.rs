//! Sons de um .ff: a lista dos que ele cita, como cada um toca, e os que ainda não existem no jogo.
use std::path::{Path, PathBuf};

use codrar_formats::lang::tr;
use codrar_formats::t;

pub use codrar_formats::zone::{Play, Sound, Tune};

use crate::RustyRarError;
use crate::change::{extension, to_pcm};
use crate::detect::detect_format;
use crate::formats::cod_fmt;
use crate::model::ArchiveFormat;
use crate::pending;

/// Um áudio do disco que vira um som novo do jogo.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSound {
    pub file: PathBuf,
    /// O nome que os scripts usam para tocar. Mais de um arquivo com o mesmo nome são variações, que o jogo sorteia.
    pub name: String,
    /// No BO2, o jogo lê do disco enquanto toca, em vez de deixar na memória. No WaW e no BO1 é sempre assim.
    pub streamed: bool,
    pub play: Play,
}

/// Um som mais longo do que isto não fica na memória do jogo.
const LONG: f32 = 10.0;

impl NewSound {
    /// As escolhas de partida para um arquivo, que é lido para saber quanto dura.
    pub fn of(file: &Path) -> Result<(Self, f32), RustyRarError> {
        let shown = file.file_name().unwrap_or_default().to_string_lossy();
        let pcm = to_pcm(&shown, &std::fs::read(file)?)?;
        let seconds = pcm.samples.len() as f32 / (f32::from(pcm.channels.max(1)) * pcm.rate.max(1) as f32);
        if pcm.samples.is_empty() {
            return Err(RustyRarError::Other(t!("{shown} não tem som nenhum.", "{shown} has no sound in it.")));
        }
        // Um som longo costuma ser música, que toca igual em todo lugar.
        let play = Play { placed: seconds < LONG, looping: false, volume: 0.5, near: 200.0, far: 2000.0 };
        Ok((Self { file: file.to_path_buf(), name: suggest(file), streamed: seconds >= LONG, play }, seconds))
    }
}

/// O nome de um som a partir do nome do arquivo.
pub fn suggest(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut out = String::new();
    for c in stem.chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        };
        if c != '_' || !out.is_empty() && !out.ends_with('_') {
            out.push(c);
        }
    }
    out.truncate(LONGEST);
    let out = out.trim_end_matches('_');
    if out.is_empty() { "som".to_owned() } else { out.to_owned() }
}

const LONGEST: usize = 60;

/// O jogo só acha um som com letras sem acento, números e sublinhado no nome.
pub fn check_name(name: &str) -> Result<(), RustyRarError> {
    if !name.is_empty() && name.len() <= LONGEST && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
        return Ok(());
    }
    Err(RustyRarError::Other(t!(
        "O nome de som “{name}” não serve. Use só letras sem acento, números e _, com até {LONGEST} caracteres.",
        "The sound name “{name}” does not work. Use only unaccented letters, numbers and _, up to {LONGEST} characters."
    )))
}

/// Um arquivo que pode virar um som novo.
pub fn is_audio(file: &Path) -> bool {
    crate::change::is_sound(&extension(&file.to_string_lossy().replace('\\', "/")))
}

/// Os sons que um .ff cita, com as mudanças ainda não aplicadas.
pub fn list(archive: &Path) -> Result<Vec<Sound>, RustyRarError> {
    let live = pending::live(archive);
    if detect_format(&live)? != ArchiveFormat::FastFile {
        return Err(RustyRarError::Other(tr("Só um .ff tem lista de sons.", "Only a .ff has a sound list.").into()));
    }
    cod_fmt::sounds(&live)
}

/// Um som criado pelo CODRAR, que pode dar lugar a outro de mesmo nome.
pub fn made_here(s: &Sound) -> bool {
    s.bank.ends_with("_codrar.all") || s.bank.is_empty() && s.file.starts_with("codrar/")
}
