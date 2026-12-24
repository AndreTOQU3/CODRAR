//! Itens que passam de um .ff para outro com tudo o que eles usam, e o índice de um jogo inteiro.
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::library::Library;
use rustyrar_core::{CancelToken, ChangeOptions, ChangeSummary, Existing, Graft, ProgressTracker, RustyRarError, change_package, list_archive, project, read_entry};
use std::fs;
use std::path::{Path, PathBuf};

fn change(o: ChangeOptions) -> Result<ChangeSummary, RustyRarError> {
    change_package(&o, &ProgressTracker::noop("teste"), &CancelToken::new())
}

fn names(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = list_archive(p, None).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
    v.sort();
    v
}

/// Um .ff com uma nota e uma tabela. No WaW, também um arquivo de menus com dois menus dentro.
fn donor(dir: &Path, game: Game, name: &str) -> PathBuf {
    let ff = dir.join(name);
    project::create_blank(&ff, game).unwrap();
    let from = dir.join(format!("de {name}"));
    let write = |rel: &str, text: &str| {
        let p = from.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    let menu = |name: &str| format!("menuDef\n{{\nname \"{name}\"\nrect 0 0 640 480\nitemDef\n{{\nname \"texto\"\nrect 10 10 100 20\n}}\n}}\n");
    if game == Game::WorldAtWar {
        write("ui/tudo.menu", &format!("{{\n{}{}}}\n", menu("um"), menu("dois")));
    }
    write("notas/nota.cfg", &format!("set a {name}\n"));
    write("mp/tabela.csv", "a,b\n1,2\n");
    let inputs = fs::read_dir(&from).unwrap().map(|e| e.unwrap().path()).collect();
    change(ChangeOptions { archive: ff.clone(), inputs, ..Default::default() }).unwrap();
    ff
}

fn bring(to: &Path, from: &Path, items: &[&str], existing: Existing) -> Result<ChangeSummary, RustyRarError> {
    let graft = Graft { from: from.to_path_buf(), items: items.iter().map(|i| i.to_string()).collect() };
    change(ChangeOptions { archive: to.to_path_buf(), graft: Some(graft), existing, ..Default::default() })
}

fn text(p: &Path, item: &str) -> String {
    String::from_utf8(read_entry(p, item, None, 1 << 30).unwrap().0).unwrap()
}

#[test]
fn traz_itens_com_o_que_eles_usam() {
    let nota = "rawfile/notas/nota.cfg";
    for game in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (donor(dir.path(), game, "origem.ff"), dir.path().join("mod.ff"));
        project::create_blank(&to, game).unwrap();
        let before = fs::read(&from).unwrap();

        // Uma tabela sozinha, e depois a pasta das notas inteira.
        let s = bring(&to, &from, &["stringtable/mp/tabela.csv"], Existing::Ask).unwrap();
        assert_eq!((s.added, s.replaced), (1, 0));
        assert_eq!(names(&to), ["stringtable/mp/tabela.csv"]);
        assert_eq!(bring(&to, &from, &["rawfile"], Existing::Ask).unwrap().added, 1);
        assert_eq!(text(&to, nota), "set a origem.ff\n");

        // O que já existe só é trocado se a pessoa quiser.
        let other = donor(dir.path(), game, "outra.ff");
        let both = ["stringtable/mp/tabela.csv", nota];
        match bring(&to, &other, &both, Existing::Ask) {
            Err(RustyRarError::Replaces { names, others }) => assert_eq!((names.len(), others), (2, false)),
            r => panic!("{r:?}"),
        }
        assert_eq!(bring(&to, &other, &both, Existing::Skip).unwrap().added, 0);
        assert_eq!(text(&to, nota), "set a origem.ff\n");
        let s = bring(&to, &other, &both, Existing::Replace).unwrap();
        assert_eq!((s.added, s.replaced), (0, 2));
        assert_eq!(text(&to, nota), "set a outra.ff\n");
        assert_eq!(names(&to).len(), 2);

        // Os menus de um arquivo vêm com ele.
        if game == Game::WorldAtWar {
            let s = bring(&to, &from, &["menulist/ui/tudo.menu"], Existing::Ask).unwrap();
            assert!(s.added == 1 && s.notes.iter().any(|n| n.contains('2')), "{:?}", s.notes);
            assert_eq!(names(&to), ["menu/dois.menu", "menu/um.menu", "menulist/ui/tudo.menu", nota, "stringtable/mp/tabela.csv"]);
        }
        assert!(matches!(bring(&to, &from, &["rawfile/nada.cfg"], Existing::Ask), Err(RustyRarError::EntryNotFound(_))));
        assert_eq!(fs::read(&from).unwrap(), before);
    }
}

#[test]
fn so_traz_do_mesmo_jogo() {
    let dir = tempfile::tempdir().unwrap();
    let from = donor(dir.path(), Game::BlackOps, "origem.ff");
    let to = dir.path().join("mod.ff");
    project::create_blank(&to, Game::BlackOps2).unwrap();
    let before = fs::read(&to).unwrap();
    assert!(bring(&to, &from, &["rawfile/notas/nota.cfg"], Existing::Ask).is_err());
    assert_eq!(fs::read(&to).unwrap(), before);
}

#[test]
fn acha_um_item_no_jogo_inteiro() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("jogo");
    let zone = game.join("zone").join("english");
    fs::create_dir_all(&zone).unwrap();
    fs::create_dir_all(game.join("main")).unwrap();
    let ff = donor(dir.path(), Game::BlackOps, "origem.ff");
    fs::copy(&ff, zone.join("a.ff")).unwrap();
    fs::copy(&ff, game.join("zone").join("b.ff")).unwrap();
    fs::write(zone.join("ruim.ff"), b"nada").unwrap();
    project::create_blank(&game.join("main").join("c.iwd"), Game::BlackOps).unwrap();
    let saved = dir.path().join("jogo.idx");
    let open = || Library::open(&game, Some(&saved), &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
    let l = open();
    assert_eq!((l.packages.len(), l.unread.len()), (3, 1));
    let h = l.find("NOTA raw", &|_| true, 10);
    assert_eq!((h.total, h.hits[0].item.as_str(), h.hits[0].packages.len()), (1, "rawfile/notas/nota.cfg", 2));
    assert_eq!(l.find("a", &|p| p.starts_with("stringtable/"), 10).total, 1);
    assert_eq!((l.find("nota nada", &|_| true, 10).total, l.find(" ", &|_| true, 10).total), (0, 0));

    // O índice guardado acompanha o que muda na pasta.
    fs::remove_file(zone.join("a.ff")).unwrap();
    let l = open();
    let h = l.find("tabela", &|_| true, 10);
    assert_eq!((l.packages.len(), h.hits[0].packages.len()), (2, 1));
    assert_eq!(l.place(h.hits[0].packages[0]), game.join("zone").join("b.ff"));
}

#[test]
fn carrega_uma_pasta_inteira() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("pasta");
    fs::create_dir_all(base.join("dentro/mais")).unwrap();
    let ff = donor(dir.path(), Game::BlackOps, "origem.ff");
    fs::copy(&ff, base.join("dentro/a.ff")).unwrap();
    fs::write(base.join("dentro/mais/Musica.mp3"), b"som").unwrap();
    fs::write(base.join("dentro/a.ff.bak"), b"nada").unwrap();
    fs::write(base.join("foto.png"), b"foto").unwrap();
    let open = |p: &[std::path::PathBuf]| Library::folder(p, None, &ProgressTracker::noop("teste"), &CancelToken::new());
    let l = open(&[base.clone()]).unwrap();
    assert_eq!((l.root.clone(), l.packages.len(), l.unread.len()), (base.clone(), 2, 0));
    assert!(l.packages[1].is_loose() && l.packages[1].items().map(|i| i.0).eq(["dentro/mais/Musica.mp3", "foto.png"]));
    // Sem palavras, aparece tudo. Dá para ficar só com um dos arquivos.
    let all = l.search("", &|_| true, None, 1000);
    assert_eq!(all.total, l.packages[0].len() + 2);
    assert_eq!(l.search("", &|_| true, Some(1), 1000).total, 2);
    assert_eq!(l.search("musica", &|_| true, None, 10).hits[0].item, "dentro/mais/Musica.mp3");
    assert_eq!(l.images("Foto"), [(base.join("foto.png"), None)]);
    // Arquivos escolhidos: vale a pasta em que todos estão.
    let some = open(&[base.join("foto.png"), base.join("dentro/a.ff")]).unwrap();
    assert_eq!((some.root.clone(), some.place(0), some.packages.len()), (base.clone(), base.join("dentro/a.ff"), 2));
    fs::create_dir_all(dir.path().join("vazia")).unwrap();
    assert!(open(&[dir.path().join("vazia")]).is_err());
}
