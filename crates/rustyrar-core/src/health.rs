//! A conferência de um mod: o que falta, o que se repete, o que ninguém usa e o que ocupa espaço.
use std::path::Path;

use crate::RustyRarError;
use crate::formats::cod_fmt;
use crate::library::Library;
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};

#[derive(Debug, Clone, Default)]
pub struct Health {
    pub lines: Vec<Line>,
    /// O jogo foi consultado. Sem ele, não dá para dizer se um item citado existe.
    pub checked: bool,
}

/// Um item do pacote.
#[derive(Debug, Clone, Default)]
pub struct Line {
    pub path: String,
    /// Quanto ele ocupa no pacote descompactado.
    pub size: u64,
    /// O pacote só cita este item, sem ter o conteúdo.
    pub cited: bool,
    /// Os itens que ele usa, e os que usam ele.
    pub uses: Vec<usize>,
    pub used_by: Vec<usize>,
    /// Um texto do pacote tem o nome dele.
    pub told: bool,
    /// Nada no pacote parece usar este item.
    pub alone: bool,
    /// Os pacotes do jogo que têm um item com este nome.
    pub game: Vec<usize>,
    /// Outro .ff da mesma pasta que tem o item citado.
    pub near: Option<String>,
    pub pixels: Pixels,
}

/// Onde estão os pixels de uma imagem.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Pixels {
    /// No próprio pacote ou num arquivo que o jogo lê com ele.
    #[default]
    Here,
    /// Só nestes .ipak, que o pacote não manda o jogo ler.
    Unread(Vec<String>),
    /// Em lugar nenhum deste computador.
    Lost,
}

impl Line {
    /// Citado, e não existe em nenhum pacote conhecido.
    pub fn missing(&self) -> bool {
        self.cited && self.game.is_empty() && self.near.is_none()
    }

    /// O jogo também tem um item com este nome.
    pub fn repeated(&self) -> bool {
        !self.cited && !self.game.is_empty()
    }
}

/// Confere um .ff, com as mudanças ainda não aplicadas.
pub fn check(archive: &Path, library: Option<&Library>, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Health, RustyRarError> {
    cod_fmt::health(&pending::live(archive), library, tracker, cancel)
}
