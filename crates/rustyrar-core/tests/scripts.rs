//! A verificação dos scripts, com um mod inventado.
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::scripts::{self, Level, Report};
use rustyrar_core::{CancelToken, ChangeOptions, ProgressTracker, change_package, project};
use std::fs;
use std::path::{Path, PathBuf};

fn quiet() -> (ProgressTracker, CancelToken) {
    (ProgressTracker::noop("teste"), CancelToken::new())
}

fn check(target: &Path, game: Game) -> Report {
    let (t, c) = quiet();
    scripts::check(target, None, game, &t, &c).unwrap()
}

fn write(p: PathBuf, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// Nível, script, linha e o começo do texto.
fn short(r: &Report) -> Vec<(Level, &str, usize, String)> {
    r.problems.iter().map(|p| (p.level, p.script.as_str(), p.line, p.text.chars().take(44).collect())).collect()
}

#[test]
fn acha_os_erros_de_um_mod_do_bo2() {
    let base = std::env::temp_dir().join(format!("codrar-scripts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let folder = base.join("mods/meu");
    // Dentro do .ff, compilados.
    let from = base.join("de");
    write(from.join("script/maps/mp/zombies/_meu.gsc"), "#include maps\\mp\\_utility;\n#include maps\\mp\\zombies\\_zm_utility;\n\nmain()\n{\n\tif ( is_player_valid( level.x ) )\n\t\tajuda( 1 );\n\n\tmaps\\mp\\zombies\\_zm_utility::nada();\n}\n\najuda( a )\n{\n\tself giveweapon( \"ray_gun_zm\" );\n}\n");
    fs::create_dir_all(&folder).unwrap();
    let ff = folder.join("mod.ff");
    project::create_blank(&ff, Game::BlackOps2).unwrap();
    let (t, c) = quiet();
    change_package(&ChangeOptions { archive: ff.clone(), inputs: vec![from.join("script")], ..Default::default() }, &t, &c).unwrap();
    // E soltos na pasta do mod, em texto.
    write(folder.join("scripts/zm/certo.gsc"), "#include maps\\mp\\zombies\\_meu;\n\ninit()\n{\n\tajuda( 1 );\n\tlevel thread maps\\mp\\zombies\\_meu::main();\n\treplacefunc( maps\\mp\\zombies\\_zm_utility::is_player_valid, ::init );\n}\n");
    write(folder.join("scripts/zm/quebrado.gsc"), "init()\n{\n\ta = ;\n}\n");
    write(folder.join("scripts/zm/errado.gsc"), "#include maps\\nao_existe;\n\ninit()\n{\n\tmaps\\mp\\zombies\\_meu::sumiu();\n\tmaps\\mp\\nada::main();\n\tgetent( \"a\" );\n}\n");
    write(folder.join("scripts/zm/longe.gsc"), "init()\n{\n\tis_player_valid( 1 );\n\testa_nao_existe( 1 );\n\tajudante( 1, 2 );\n}\n\najudante( a )\n{\n}\n");
    let r = check(&ff, Game::BlackOps2);
    use Level::{Error, Note, Warning};
    let text = |t: &str| t.chars().take(44).collect::<String>();
    assert_eq!(r.scripts, 5);
    assert_eq!(
        short(&r),
        [
            (Error, "maps/mp/zombies/_meu.gsc", 9, text("Chama maps\\mp\\zombies\\_zm_utility::nada, mas esse")),
            (Error, "scripts/zm/errado.gsc", 5, text("Chama maps\\mp\\zombies\\_meu::sumiu, mas esse script")),
            (Error, "scripts/zm/errado.gsc", 6, text("Chama maps\\mp\\nada::main, mas o script maps\\mp\\nada")),
            (Error, "scripts/zm/quebrado.gsc", 3, text("Erro de escrita: ';' está fora do lugar.")),
            (Warning, "scripts/zm/errado.gsc", 7, text("Passa 1 valor para getent, que precisa de pelo menos 2.")),
            (Warning, "scripts/zm/longe.gsc", 4, text("A função esta_nao_existe não existe no mod, no jogo")),
            (Note, "scripts/zm/errado.gsc", 1, text("Inclui maps\\nao_existe, um script que não existe")),
            (Note, "scripts/zm/longe.gsc", 3, text("A função is_player_valid não está neste script nem nos que")),
            (Note, "scripts/zm/longe.gsc", 5, text("Passa 2 valores para ajudante, que só recebe 1.")),
        ]
    );
    assert!(r.unread.is_empty() && r.problems[0].place.file == ff && r.problems[0].place.entry.as_deref() == Some("script/maps/mp/zombies/_meu.gsc"), "{:?}", r.problems[0]);
    assert!(r.problems[3].place.entry.is_none() && r.problems[3].place.file.is_file());

    // Só a pasta, sem abrir o pacote, dá o mesmo resultado.
    assert_eq!(short(&check(&folder, Game::BlackOps2)), short(&r));
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn nos_outros_jogos_um_include_que_falta_e_erro() {
    let base = std::env::temp_dir().join(format!("codrar-scripts-t4-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    write(base.join("maps/meu.gsc"), "#include maps\\_utility;\n#include maps\\_nada;\n\nmain()\n{\n\tflag_init( \"x\" );\n\tb = abs( 2 );\n}\n\nabs( a )\n{\n\treturn a;\n}\n");
    write(base.join("maps/ruim.gsc"), "main()\n{\n\ta = 1\n}\n");
    for game in [Game::WorldAtWar, Game::BlackOps] {
        let r = check(&base, game);
        let list: Vec<(Level, &str, usize)> = r.problems.iter().map(|p| (p.level, p.script.as_str(), p.line)).collect();
        assert_eq!(list, [(Level::Error, "maps/meu.gsc", 2), (Level::Warning, "maps/ruim.gsc", 4)], "{:?}", r.problems);
    }
    fs::remove_dir_all(&base).unwrap();
}
