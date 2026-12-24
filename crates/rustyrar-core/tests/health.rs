//! A conferência de um mod, com um jogo inventado.
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::health::{self, Health, Line, Pixels};
use rustyrar_core::library::Library;
use rustyrar_core::{CancelToken, ChangeOptions, ProgressTracker, change_package, list_archive, project};
use std::fs;
use std::path::{Path, PathBuf};

fn quiet() -> (ProgressTracker, CancelToken) {
    (ProgressTracker::noop("teste"), CancelToken::new())
}

fn change(o: ChangeOptions) {
    let (t, c) = quiet();
    change_package(&o, &t, &c).unwrap();
}

fn write(p: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

/// Um .ff novo com tudo o que há numa pasta.
fn pack(ff: &Path, game: Game, from: &Path) {
    fs::create_dir_all(ff.parent().unwrap()).unwrap();
    project::create_blank(ff, game).unwrap();
    let inputs: Vec<PathBuf> = fs::read_dir(from).unwrap().map(|e| e.unwrap().path()).collect();
    change(ChangeOptions { archive: ff.to_path_buf(), inputs, ..Default::default() });
}

fn png(p: &Path) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8 * 4, y as u8 * 4, 40, 255])).save(p).unwrap();
}

fn line<'a>(h: &'a Health, path: &str) -> &'a Line {
    h.lines.iter().find(|l| l.path == path).unwrap_or_else(|| panic!("{path} não está em {:?}", h.lines.iter().map(|l| &l.path).collect::<Vec<_>>()))
}

#[test]
fn acha_o_que_falta_o_que_repete_e_o_que_ninguem_usa() {
    let dir = tempfile::tempdir().unwrap();
    let (t, c) = quiet();
    let menu = |name: &str| format!("menuDef\n{{\nname \"{name}\"\nrect 0 0 640 480\n}}\n");
    let files = dir.path().join("mod");
    write(&files.join("ui/tudo.menu"), format!("{{\n{}{}{}}}\n", menu("um"), menu("dois"), menu("tres")));
    write(&files.join("notas/nota.cfg"), "set mapa foto_usada\n");
    png(&files.join("images/foto_usada.png"));
    png(&files.join("images/foto_esquecida.png"));
    let ff = dir.path().join("mods/meu/mod.ff");
    pack(&ff, Game::WorldAtWar, &files);
    change(ChangeOptions { archive: ff.clone(), remove: vec!["menu/um.menu".into(), "menu/dois.menu".into(), "menu/tres.menu".into()], ..Default::default() });

    let iwd = dir.path().join("mods/meu/mod.iwd");
    project::create_blank(&iwd, Game::WorldAtWar).unwrap();
    change(ChangeOptions { archive: iwd, inputs: vec![files.join("images/foto_usada.png")], folder: "images".into(), game: Some(Game::WorldAtWar), ..Default::default() });

    // Um dos menus está num pacote do jogo e outro num .ff ao lado do mod.
    let game = dir.path().join("jogo");
    write(&dir.path().join("a/ui/a.menu"), format!("{{\n{}}}\n", menu("um")));
    write(&dir.path().join("a/notas/nota.cfg"), "do jogo\n");
    pack(&game.join("zone/english/common.ff"), Game::WorldAtWar, &dir.path().join("a"));
    write(&dir.path().join("b/ui/b.menu"), format!("{{\n{}}}\n", menu("dois")));
    pack(&dir.path().join("mods/meu/outro.ff"), Game::WorldAtWar, &dir.path().join("b"));
    let library = Library::open(&game, None, &t, &c).unwrap();

    let before = fs::read(&ff).unwrap();
    let h = health::check(&ff, Some(&library), &t, &c).unwrap();
    assert!(h.checked);
    let of = |name: &str| line(&h, &format!("menu/{name}.menu"));
    assert!(of("um").cited && !of("um").missing() && of("um").game == [0], "{:?}", of("um"));
    assert_eq!((of("dois").missing(), of("dois").near.as_deref()), (false, Some("outro.ff")));
    assert!(of("tres").missing());
    let list = h.lines.iter().position(|l| l.path == "menulist/ui/tudo.menu").unwrap();
    assert!(of("tres").used_by == [list] && h.lines[list].uses.len() == 3);
    assert!(line(&h, "rawfile/notas/nota.cfg").repeated());

    // Uma foto é citada pela nota; a outra, por ninguém. No WaW, os pixels ficam num .iwd, e só uma está nele.
    let (used, lost) = (line(&h, "image/foto_usada.iwi"), line(&h, "image/foto_esquecida.iwi"));
    assert!(used.told && !used.alone && lost.alone && !lost.repeated(), "{used:?} {lost:?}");
    assert_eq!((&used.pixels, &lost.pixels), (&Pixels::Here, &Pixels::Lost));
    assert_eq!(h.lines.iter().filter(|l| l.pixels != Pixels::Here).count(), 1);

    // Sem o jogo, só dá para saber o que está na pasta do mod. Um script solto dela também conta.
    write(&dir.path().join("mods/meu/scripts/a.gsc"), "x = \"foto_esquecida\";");
    let h = health::check(&ff, None, &t, &c).unwrap();
    assert!(!h.checked && line(&h, "menu/um.menu").missing() && !line(&h, "image/foto_esquecida.iwi").alone);
    assert_eq!(fs::read(&ff).unwrap(), before);
}

#[test]
fn manda_o_jogo_ler_mais_ipak() {
    let dir = tempfile::tempdir().unwrap();
    let (t, c) = quiet();
    write(&dir.path().join("mod/nota.cfg"), "um\n");
    let ff = dir.path().join("mod.ff");
    pack(&ff, Game::BlackOps2, &dir.path().join("mod"));
    let names = || list_archive(&ff, None).unwrap().entries.into_iter().map(|e| e.path).collect::<Vec<_>>();
    for paks in [vec!["dlczm1", "dlczm3"], vec!["DLCZM3", "zm"]] {
        change(ChangeOptions { archive: ff.clone(), read: paks.into_iter().map(String::from).collect(), ..Default::default() });
    }
    let table = names().into_iter().find(|n| n.starts_with("keyvaluepairs/")).expect("sem a tabela");
    let text = String::from_utf8(rustyrar_core::read_entry(&ff, &table, None, 1 << 30).unwrap().0).unwrap();
    for (pak, n) in [("\"dlczm1\"", 1), ("\"dlczm3\"", 1), ("\"zm\"", 1)] {
        assert_eq!(text.matches(pak).count(), n, "{pak} em {text}");
    }
    assert!(names().contains(&"rawfile/nota.cfg".to_owned()));

    // Os outros jogos não têm essa lista, e pedir o que já é lido não muda nada.
    let before = fs::read(&ff).unwrap();
    change(ChangeOptions { archive: ff.clone(), read: vec!["zm".into()], ..Default::default() });
    assert_eq!(fs::read(&ff).unwrap(), before);
    let old = dir.path().join("velho.ff");
    pack(&old, Game::BlackOps, &dir.path().join("mod"));
    assert!(change_package(&ChangeOptions { archive: old, read: vec!["zm".into()], ..Default::default() }, &t, &c).is_err());
}
