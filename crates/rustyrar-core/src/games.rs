//! Onde ficam os jogos neste computador: um mod usa texturas, sons e itens que só existem lá.
use codrar_formats::fastfile::Game;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

static ROOTS: LazyLock<RwLock<HashMap<Game, PathBuf>>> = LazyLock::new(RwLock::default);

/// Diz onde está um jogo. A pasta é a que tem `zone` dentro.
pub fn set(game: Game, root: Option<PathBuf>) {
    let mut all = ROOTS.write().unwrap_or_else(|e| e.into_inner());
    match root {
        Some(r) => all.insert(game, r),
        None => all.remove(&game),
    };
}

/// As pastas dos jogos que o Plutonium já sabe, para as que a pessoa ainda não escolheu.
pub fn find() {
    let Some(file) = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Plutonium").join("config.json")) else { return };
    let Some(all) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { return };
    for (game, key) in [(Game::WorldAtWar, "t4Path"), (Game::BlackOps, "t5Path"), (Game::BlackOps2, "t6Path")] {
        let dir = all[key].as_str().filter(|d| !d.is_empty()).map(PathBuf::from);
        if let Some(dir) = dir.filter(|d| root(game).is_none() && is_game(d)) {
            set(game, Some(dir));
        }
    }
}

pub fn root(game: Game) -> Option<PathBuf> {
    ROOTS.read().unwrap_or_else(|e| e.into_inner()).get(&game).filter(|r| r.is_dir()).cloned()
}

/// Se uma pasta é mesmo a de um jogo, e não a de um mod que também tem `zone`: um jogo traz dezenas de pacotes.
pub fn is_game(root: &Path) -> bool {
    let count = |dir: &Path| {
        let found = std::fs::read_dir(dir).into_iter().flatten().flatten();
        found.filter(|f| Path::new(&f.file_name()).extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"))).take(20).count()
    };
    let zone = root.join("zone");
    count(&zone) == 20 || std::fs::read_dir(&zone).into_iter().flatten().flatten().any(|d| count(&d.path()) == 20)
}

/// A pasta do jogo a que um pacote pertence, quando ele está em `<jogo>/zone/<idioma>`.
pub fn of(package: &Path) -> Option<PathBuf> {
    let zone = package.ancestors().skip(1).find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("zone")))?;
    zone.parent().map(Path::to_path_buf)
}
