//! Preferências em %APPDATA%\CODRAR\config.json.
use crate::theme::Theme;
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::lang;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// Português num Windows em português do Brasil, inglês nos demais.
    #[default]
    Automatico,
    Portugues,
    Ingles,
}

/// Se vale o limite do BO2 para os nomes e os textos de um script.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scripts {
    /// Até 64 KB, como no jogo.
    #[default]
    Vanilla,
    /// Sem limite.
    Modern,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub recent: Vec<PathBuf>,
    pub folder: Option<PathBuf>,
    /// A pasta do último projeto de mod.
    pub project: Option<PathBuf>,
    /// Onde está cada jogo. É guardado quando a pessoa abre um pacote dele.
    pub games: BTreeMap<Game, PathBuf>,
    pub volume: f32,
    pub autoplay: bool,
    pub repeat: bool,
    pub convert: bool,
    /// Extrai os scripts compilados do BO2 como código-fonte.
    pub decompile: bool,
    pub hide_references: bool,
    pub language: Language,
    pub theme: Theme,
    /// Filtros e busca só na pasta aberta do pacote, e não nele inteiro.
    pub focus: bool,
    pub scripts: Scripts,
    /// Na prévia de um script, mostra os bytes compilados.
    pub show_compiled: bool,
    /// Sem ele, inserir, renomear, apagar, copiar, colar, recortar, desfazer e refazer não funcionam.
    pub edit_mode: bool,
    /// Sugere funções e palavras enquanto a pessoa escreve no editor.
    pub autocomplete: bool,
    /// Mostra as tabelas .csv em grade no editor.
    pub grid: bool,
    /// Mostra as armas em campos no editor.
    pub fields: bool,
    /// Avisa antes de inserir, renomear, colar, recortar ou apagar itens de um pacote, e antes de mudar os sons dele.
    pub warn_insert: bool,
    /// Pergunta antes de substituir itens de um pacote. Sem isso, eles são trocados direto.
    pub warn_replace: bool,
    /// Avisa antes de gravar as mudanças no pacote original.
    pub warn_apply: bool,
    /// Pergunta antes de substituir arquivos do disco ao extrair.
    pub warn_overwrite: bool,
    /// Guarda o pacote original como `.bak` na primeira vez que as mudanças são gravadas.
    pub backup_insert: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            folder: None,
            project: None,
            games: BTreeMap::new(),
            volume: 0.8,
            autoplay: false,
            repeat: false,
            convert: false,
            decompile: false,
            hide_references: true,
            language: Language::Automatico,
            theme: Theme::Roxo,
            focus: false,
            scripts: Scripts::Vanilla,
            show_compiled: false,
            edit_mode: false,
            autocomplete: true,
            grid: true,
            fields: true,
            warn_insert: true,
            warn_replace: true,
            warn_apply: true,
            warn_overwrite: true,
            backup_insert: true,
        }
    }
}

/// Onde o CODRAR guarda o que é dele.
pub fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("CODRAR"))
}

fn file() -> Option<PathBuf> {
    Some(folder()?.join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        file().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn apply_language(&self) {
        lang::set_english(match self.language {
            Language::Automatico => !lang::system_is_brazilian(),
            Language::Portugues => false,
            Language::Ingles => true,
        });
    }
    pub fn apply_scripts(&self) {
        rustyrar_core::gsc::set_modern(self.scripts == Scripts::Modern);
    }
    pub fn save(&self) {
        if let (Some(p), Ok(data)) = (file(), serde_json::to_vec_pretty(self)) {
            let _ = p.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(p, data);
        }
    }
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(8);
        self.folder = if path.is_dir() { Some(path.to_path_buf()) } else { path.parent().map(Path::to_path_buf) };
        self.save();
    }
}
