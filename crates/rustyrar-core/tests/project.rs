//! Pacotes feitos do zero e projetos de mod, com arquivos inventados.
use std::fs;
use std::path::Path;

use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::project::{self, Project};
use rustyrar_core::{CancelToken, ChangeOptions, ProgressTracker, change_package, list_archive};

fn names(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = list_archive(p, None).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
    v.sort();
    v
}

fn read_entry(p: &Path, entry: &str) -> Vec<u8> {
    rustyrar_core::read_entry(p, entry, None, 1 << 30).unwrap().0
}

fn write(p: &Path, text: impl AsRef<[u8]>) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn wav() -> Vec<u8> {
    let data: Vec<u8> = (0..4800i32).flat_map(|i| (((i * 97) % 2000 - 1000) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(48000u32.to_le_bytes());
    w.extend(96000u32.to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}

fn png(p: &Path) {
    let img = image::RgbaImage::from_fn(32, 32, |x, y| image::Rgba([x as u8 * 8, y as u8 * 8, 40, 255]));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    img.save(p).unwrap();
}

fn quiet() -> (ProgressTracker, CancelToken) {
    (ProgressTracker::noop("teste"), CancelToken::new())
}

#[test]
fn pacotes_vazios_abrem_e_recebem_itens() {
    let dir = tempfile::tempdir().unwrap();
    let (t, c) = quiet();
    let nota = dir.path().join("nota.cfg");
    write(&nota, "set a 1\n");
    for (i, game) in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2].into_iter().enumerate() {
        let ff = dir.path().join(format!("novo{i}.ff"));
        project::create_blank(&ff, game).unwrap();
        assert!(names(&ff).is_empty());
        change_package(&ChangeOptions { archive: ff.clone(), inputs: vec![nota.clone()], ..Default::default() }, &t, &c).unwrap();
        assert_eq!(names(&ff), ["rawfile/nota.cfg"]);
        assert_eq!(read_entry(&ff, "rawfile/nota.cfg"), b"set a 1\n");
    }
    let foto = dir.path().join("foto.png");
    png(&foto);
    let ipak = dir.path().join("novo.ipak");
    project::create_blank(&ipak, Game::BlackOps2).unwrap();
    assert!(names(&ipak).is_empty());
    change_package(&ChangeOptions { archive: ipak.clone(), inputs: vec![foto], ..Default::default() }, &t, &c).unwrap();
    assert_eq!(names(&ipak).len(), 1);
}

#[test]
fn nomes_e_tipos_que_nao_servem() {
    let dir = tempfile::tempdir().unwrap();
    for (name, game) in [("a.ipak", Game::BlackOps), ("a.iwd", Game::BlackOps2), ("com espaço.ff", Game::BlackOps2), ("a.zip", Game::BlackOps), (".ff", Game::BlackOps)] {
        assert!(project::create_blank(&dir.path().join(name), game).is_err(), "{name}");
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn itens_de_mesmo_nome_em_pastas_diferentes_nao_se_trocam() {
    let dir = tempfile::tempdir().unwrap();
    let (t, c) = quiet();
    let ff = dir.path().join("mod.ff");
    project::create_blank(&ff, Game::BlackOps).unwrap();
    for folder in ["maps/a", "maps/b"] {
        let file = dir.path().join("foo.cfg");
        write(&file, folder);
        let placed = vec![(file, format!("rawfile/{folder}/foo.cfg"))];
        let s = change_package(&ChangeOptions { archive: ff.clone(), placed, exact: true, ..Default::default() }, &t, &c).unwrap();
        assert_eq!((s.added, s.replaced), (1, 0));
    }
    assert_eq!(names(&ff), ["rawfile/maps/a/foo.cfg", "rawfile/maps/b/foo.cfg"]);
    assert_eq!(read_entry(&ff, "rawfile/maps/a/foo.cfg"), b"maps/a");
}

#[test]
fn projeto_monta_e_completa_outro_mod() {
    let (t, c) = quiet();
    for game in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projeto");
        write(&root.join("maps/teste.gsc"), "main()\n{\n    level.teste = 1;\n}\n");
        write(&root.join("mp/tabela.csv"), "a,b\n1,2\n");
        write(&root.join("desktop.ini"), "x");
        write(&root.join(".git/config"), "x");
        // Uma anotação e um tipo que não volta para o .ff não impedem o resto.
        write(&root.join("leia.docx"), "x");
        write(&root.join("fx/fogo.json"), "{}");
        png(&root.join("images/foto.png"));
        if game != Game::BlackOps2 {
            write(&root.join("sound/meu/som.wav"), wav());
        }
        let p = Project { game, name: "mod".into(), output: "_pronto".into(), base: None, sounds: Default::default() };
        p.save(&root).unwrap();
        assert_eq!(Project::load(&root).unwrap(), p);
        let built = p.build(&root, &t, &c).unwrap();
        assert_eq!(built.packages.len(), 2);
        assert!(built.notes[0].contains("fx/fogo.json, leia.docx"), "{:?}", built.notes);
        let out = root.join("_pronto");
        let script = if game == Game::BlackOps2 { "script/maps/teste.gsc" } else { "rawfile/maps/teste.gsc" };
        assert_eq!(names(&out.join("mod.ff")), ["image/foto.iwi", script, "stringtable/mp/tabela.csv"].map(String::from).iter().cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
        if game == Game::BlackOps2 {
            assert_eq!(names(&out.join("mod.ipak")).len(), 1);
        } else {
            assert_eq!(names(&out.join("mod.iwd")), ["images/foto.iwi", "sound/meu/som.wav"]);
            let v = codrar_formats::iwi::version(&read_entry(&out.join("mod.iwd"), "images/foto.iwi"));
            assert_eq!(v, Some(if game == Game::BlackOps { 13 } else { 6 }));
        }
        // Montar de novo não junta o que já estava pronto.
        assert_eq!(p.build(&root, &t, &c).unwrap().packages.len(), 2);

        // Um segundo projeto parte do primeiro, que não muda.
        let before = fs::read(out.join("mod.ff")).unwrap();
        write(&out.join("extra/leia.txt"), "x");
        let more = dir.path().join("mais");
        write(&more.join("novo.cfg"), "set b 2\n");
        let q = Project { game, name: "mod".into(), output: "pronto".into(), base: Some(out.clone()), sounds: Default::default() };
        let built = q.build(&more, &t, &c).unwrap();
        assert_eq!(built.packages.len(), 1);
        assert_eq!(built.copied, 2);
        let all = names(&more.join("pronto/mod.ff"));
        assert_eq!(all.len(), 4);
        assert!(all.contains(&"rawfile/novo.cfg".to_owned()) && all.contains(&script.to_owned()));
        assert!(more.join("pronto/extra/leia.txt").is_file());
        assert_eq!(fs::read(out.join("mod.ff")).unwrap(), before);
        assert!(Project { output: out.clone(), ..q.clone() }.build(&more, &t, &c).is_err());
    }
}

fn change(o: ChangeOptions) -> rustyrar_core::ChangeSummary {
    let (t, c) = quiet();
    change_package(&o, &t, &c).unwrap()
}

fn rename(p: &Path, from: &str, to: &str) -> Result<rustyrar_core::ChangeSummary, rustyrar_core::RustyRarError> {
    let (t, c) = quiet();
    change_package(&ChangeOptions { archive: p.to_path_buf(), rename: vec![(from.into(), to.into())], ..Default::default() }, &t, &c)
}

#[test]
fn renomeia_itens_num_ff() {
    for game in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let ff = dir.path().join("mod.ff");
        project::create_blank(&ff, game).unwrap();
        let root = dir.path().join("p");
        write(&root.join("maps/a/um.gsc"), "main()\n{\n    level.teste = 1;\n}\n");
        write(&root.join("maps/a/dois.gsc"), "main()\n{\n    level.teste = 2;\n}\n");
        write(&root.join("mp/tabela.csv"), "a,b\n1,2\n");
        png(&root.join("images/foto.png"));
        change(ChangeOptions { archive: ff.clone(), inputs: fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).collect(), ..Default::default() });
        let kind = if game == Game::BlackOps2 { "script" } else { "rawfile" };
        assert!(rename(&ff, "stringtable/mp/tabela.csv", "rawfile/mp/tabela.csv").is_err());
        assert!(rename(&ff, &format!("{kind}/maps/a/um.gsc"), &format!("{kind}/maps/a/dois.gsc")).is_err());
        rename(&ff, "stringtable/mp/tabela.csv", "stringtable/mp/outra_bem_maior.csv").unwrap();
        rename(&ff, "image/foto.iwi", "image/f.iwi").unwrap();
        // A pasta inteira.
        let s = rename(&ff, &format!("{kind}/maps/a"), &format!("{kind}/maps/pasta_nova")).unwrap();
        assert_eq!(s.replaced, 2);
        let mut want = vec!["image/f.iwi".to_owned(), format!("{kind}/maps/pasta_nova/dois.gsc"), format!("{kind}/maps/pasta_nova/um.gsc"), "stringtable/mp/outra_bem_maior.csv".to_owned()];
        want.sort();
        assert_eq!(names(&ff), want);
        assert_eq!(read_entry(&ff, "stringtable/mp/outra_bem_maior.csv").iter().filter(|c| **c == b',').count(), 2);
        let script = read_entry(&ff, &format!("{kind}/maps/pasta_nova/um.gsc"));
        if game == Game::BlackOps2 {
            assert_eq!(rustyrar_core::gsc::name(&script).unwrap(), "maps/pasta_nova/um.gsc");
            assert!(String::from_utf8(rustyrar_core::gsc::decompile("um.gsc", &script).unwrap()).unwrap().contains("level.teste = 1;"));
        } else {
            assert!(script.starts_with(b"main()"));
        }
        // O pacote também muda de nome, e no BO2 só abre assim porque foi gravado de novo.
        let (t, c) = quiet();
        let new = rustyrar_core::rename::rename_package(&ff, "outro_nome", &t, &c).unwrap();
        assert!(!ff.exists() && new.ends_with("outro_nome.ff"));
        assert_eq!(names(&new), want);
        assert!(rustyrar_core::rename::rename_package(&new, "com espaço", &t, &c).is_err());
    }
}

#[test]
fn renomeia_itens_nos_outros_pacotes() {
    let dir = tempfile::tempdir().unwrap();
    let (t, c) = quiet();
    write(&dir.path().join("e/pasta/a.txt"), "um");
    write(&dir.path().join("e/pasta/b.txt"), "dois");
    for (ext, format) in [("iwd", rustyrar_core::ArchiveFormat::Zip), ("7z", rustyrar_core::ArchiveFormat::SevenZ), ("tar.gz", rustyrar_core::ArchiveFormat::TarGz)] {
        let p = dir.path().join(format!("x.{ext}"));
        let o = rustyrar_core::CreateOptions { inputs: vec![dir.path().join("e/pasta")], output_path: p.clone(), format, level: rustyrar_core::CompressionLevel::Fast, password: None, threads: 0 };
        rustyrar_core::create_archive(&o, &t, &c).unwrap();
        rename(&p, "pasta/a.txt", "pasta/novo.txt").unwrap();
        assert!(rename(&p, "pasta/b.txt", "pasta/NOVO.txt").is_err(), "{ext}");
        rename(&p, "pasta", "outra").unwrap();
        assert_eq!(names(&p), ["outra/b.txt", "outra/novo.txt"], "{ext}");
        assert_eq!(read_entry(&p, "outra/novo.txt"), b"um");
    }
    let foto = dir.path().join("foto.png");
    png(&foto);
    let ipak = dir.path().join("x.ipak");
    project::create_blank(&ipak, Game::BlackOps2).unwrap();
    change(ChangeOptions { archive: ipak.clone(), inputs: vec![foto], ..Default::default() });
    let old = names(&ipak).remove(0);
    let before = read_entry(&ipak, &old);
    rename(&ipak, &old, "nova_foto.iwi").unwrap();
    assert_eq!(names(&ipak), ["nova_foto.iwi"]);
    assert_eq!(read_entry(&ipak, "nova_foto.iwi"), before);
}

#[test]
fn busca_e_compara() {
    use rustyrar_core::compare::{Change, compare_packages, compare_texts};
    use rustyrar_core::texts::{Query, search};
    let (t, c) = quiet();
    for game in [Game::WorldAtWar, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        write(&root.join("maps/um.gsc"), "main()\n{\n    level.Teste_x = 1;\n    wait 1;\n}\n");
        write(&root.join("maps/dois.gsc"), "main()\n{\n    level.outro = 2;\n}\n");
        write(&root.join("mp/tabela.csv"), "teste_x,b\n1,2\n");
        write(&root.join("english/localizedstrings/codrar.str"), "VERSION \"1\"\nCONFIG \"\"\nFILENOTES \"\"\n\nREFERENCE CODRAR_A\nLANG_ENGLISH \"nada\"\n\nREFERENCE CODRAR_B\nLANG_ENGLISH \"ola teste_x\"\n\nENDMARKER\n");
        let p = Project { game, name: "mod".into(), output: "s".into(), base: None, sounds: Default::default() };
        p.build(&root, &t, &c).unwrap();
        let a = root.join("s/mod.ff");
        let kind = if game == Game::BlackOps2 { "script" } else { "rawfile" };
        let q = Query { text: "TESTE_X".into(), ..Default::default() };
        let found = search(&a, None, &q, &t, &c).unwrap();
        let mut at: Vec<(String, usize)> = found.hits.iter().map(|h| (h.path.clone(), h.line)).collect();
        at.sort();
        assert_eq!(at.len(), 3, "{at:?}");
        assert_eq!(at[0], ("localize/CODRAR_B".to_owned(), 2));
        assert!(at.iter().any(|h| h.0 == format!("{kind}/maps/um.gsc")));
        let only = search(&a, None, &Query { scripts_only: true, ..q.clone() }, &t, &c).unwrap();
        assert_eq!(only.hits.len(), 1);
        assert!(search(&a, None, &Query { match_case: true, ..q }, &t, &c).unwrap().hits.is_empty());

        write(&root.join("maps/um.gsc"), "main()\n{\n    level.Teste_x = 5;\n    wait 1;\n}\n");
        write(&root.join("maps/tres.gsc"), "main()\n{\n}\n");
        fs::remove_file(root.join("maps/dois.gsc")).unwrap();
        // A pasta com o primeiro resultado também é do projeto, e sai dele aqui.
        fs::rename(root.join("s"), dir.path().join("s")).unwrap();
        Project { game, name: "mod".into(), output: "z".into(), base: None, sounds: Default::default() }.build(&root, &t, &c).unwrap();
        let (a, b) = (dir.path().join("s/mod.ff"), root.join("z/mod.ff"));
        let d = compare_packages((&a, None), (&b, None), &t, &c).unwrap();
        let got: Vec<(String, Change)> = d.differences.into_iter().map(|d| (d.path, d.change)).collect();
        assert_eq!(got, [(format!("{kind}/maps/dois.gsc"), Change::Left), (format!("{kind}/maps/tres.gsc"), Change::Right), (format!("{kind}/maps/um.gsc"), Change::Changed)]);
        let text = |p: &Path| rustyrar_core::texts::one(p, &format!("{kind}/maps/um.gsc"), None).unwrap().unwrap();
        let lines = compare_texts(&text(&a), &text(&b), 0);
        assert_eq!(lines.iter().flatten().map(|l| (l.left.is_some(), l.right.is_some())).collect::<Vec<_>>(), [(true, false), (false, true)]);
        assert!(compare_packages((&a, None), (&a, None), &t, &c).unwrap().differences.is_empty());
    }
}
