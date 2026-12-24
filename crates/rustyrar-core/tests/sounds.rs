//! Sons novos nos três jogos, e mudanças em como os sons tocam. Os áudios são gerados aqui.
use rustyrar_core::project::{self, Project, Voice};
use rustyrar_core::sounds::{self, NewSound, Play, Tune};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::{CancelToken, ChangeOptions, ChangeSummary, ProgressTracker, apply_package, change_package, list_archive, pending, read_entry};
use std::fs;
use std::path::{Path, PathBuf};

fn quiet() -> (ProgressTracker, CancelToken) {
    (ProgressTracker::noop("teste"), CancelToken::new())
}

fn change(o: ChangeOptions) -> Result<ChangeSummary, rustyrar_core::RustyRarError> {
    let (t, c) = quiet();
    change_package(&o, &t, &c)
}

fn write(p: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

/// Uma nota de meio segundo.
fn tone(dir: &Path, name: &str, hz: f32) -> PathBuf {
    let pcm: Vec<u8> = (0..22050).flat_map(|i| (((i as f32 * hz * std::f32::consts::TAU / 44100.0).sin() * 12000.0) as i16).to_le_bytes()).collect();
    let to = dir.join(format!("{name}.wav"));
    write(&to, rustyrar_core::cod::audio::wav_from_pcm(&pcm, 44100, 1));
    to
}

fn new(file: &Path, name: &str, streamed: bool, placed: bool) -> NewSound {
    NewSound { file: file.to_path_buf(), name: name.into(), streamed, play: Play { placed, looping: false, volume: 0.5, near: 150.0, far: 1800.0 } }
}

fn mod_ff(dir: &Path, game: Game) -> PathBuf {
    let ff = dir.join("mod.ff");
    project::create_blank(&ff, game).unwrap();
    write(&dir.join("p/maps/um.gsc"), "main()\n{\n    level.teste = 1;\n}\n");
    change(ChangeOptions { archive: ff.clone(), inputs: vec![dir.join("p/maps")], ..Default::default() }).unwrap();
    ff
}

#[test]
fn cria_troca_e_muda_sons() {
    for game in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let ff = mod_ff(dir.path(), game);
        let (a, b) = (tone(dir.path(), "a", 440.0), tone(dir.path(), "b", 880.0));
        let add = |list: Vec<NewSound>| change(ChangeOptions { archive: ff.clone(), sounds: list, ..Default::default() });
        let s = add(vec![new(&a, "meu_som", false, true), new(&b, "minha_musica", true, false)]).unwrap();
        assert_eq!((s.added, s.replaced), (2, 0), "{game:?}");
        // Outro lote, com uma troca e duas variações.
        let s = add(vec![new(&b, "Meu_Som", true, true), new(&a, "novo", false, false), new(&b, "novo", false, false)]).unwrap();
        assert_eq!((s.added, s.replaced), (2, 1), "{game:?}");
        let list = sounds::list(&ff).unwrap();
        let mut names: Vec<(&str, bool)> = list.iter().map(|s| (s.name.as_str(), s.placed)).collect();
        names.sort_unstable();
        assert_eq!(names, [("meu_som", true), ("minha_musica", false), ("novo", false), ("novo", false)], "{game:?}");
        let mine = list.iter().find(|s| s.name == "meu_som").unwrap();
        assert_eq!((mine.near, mine.far, mine.looping, mine.streamed), (150.0, 1800.0, false, true));
        assert!(mine.volume.iter().all(|v| (v - 0.5).abs() < 0.001));
        assert!(add(vec![new(&a, "nome ruim", false, true)]).is_err());

        // O áudio está nos arquivos ao lado do .ff.
        let audio = |s: &sounds::Sound| -> Vec<u8> {
            if game == Game::BlackOps2 {
                let bank = ff.with_file_name(format!("mod_codrar.all.{}", if s.streamed { "sabs" } else { "sabl" }));
                let listing = list_archive(&bank, None).unwrap();
                let e = listing.entries.iter().find(|e| e.crc32 == Some(s.id)).unwrap();
                read_entry(&bank, &e.path, None, 1 << 30).unwrap().0
            } else {
                let file = if s.file.starts_with("sound/") { s.file.clone() } else { format!("sound/{}", s.file) };
                read_entry(&ff.with_file_name("mod_codrar.iwd"), &file, None, 1 << 30).unwrap().0
            }
        };
        let kinds: std::collections::HashSet<Vec<u8>> = list.iter().map(&audio).collect();
        assert!(kinds.iter().all(|d| d.len() > 1000) && kinds.len() >= 2);
        assert_ne!(audio(&list.iter().filter(|s| s.name == "novo").collect::<Vec<_>>()[0]), audio(&list.iter().filter(|s| s.name == "novo").collect::<Vec<_>>()[1]));

        // Mudar como um toca não mexe nos outros.
        let t = Tune { at: mine.at, name: mine.name.clone(), volume: Some([0.2, 0.9]), distance: Some([10.0, 3000.0]), looping: Some(true) };
        change(ChangeOptions { archive: ff.clone(), tunes: vec![t], ..Default::default() }).unwrap();
        let after = sounds::list(&ff).unwrap();
        for (x, y) in list.iter().zip(&after) {
            if x.at == mine.at {
                assert_eq!((y.near, y.far, y.looping), (10.0, 3000.0, true));
                assert!((y.volume[0] - 0.2).abs() < 0.001 && (y.volume[1] - 0.9).abs() < 0.001);
            } else {
                assert_eq!(x, y);
            }
        }
        if game == Game::BlackOps2 {
            let loops = rustyrar_core::cod::soundbank::list(&ff.with_file_name("mod_codrar.all.sabs")).unwrap();
            assert_eq!(loops.iter().filter(|e| e.looping).map(|e| e.id).collect::<Vec<_>>(), [mine.id]);
        }
        // Acima de 100%, a lista fica em 100% e o áudio fica mais alto. Só o dele.
        let loud = |d: Vec<u8>| rustyrar_core::cod::audio::decode(&d).unwrap().into_pcm().unwrap().samples.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        let song = after.iter().find(|s| s.name == "minha_musica").unwrap();
        let (low, others) = (loud(audio(song)), after.iter().filter(|s| s.file != song.file).map(&audio).collect::<Vec<_>>());
        change(ChangeOptions { archive: ff.clone(), tunes: vec![Tune { at: song.at, name: song.name.clone(), volume: Some([2.0, 2.0]), distance: None, looping: None }], ..Default::default() }).unwrap();
        let after = sounds::list(&ff).unwrap();
        let song = after.iter().find(|s| s.name == "minha_musica").unwrap();
        assert!(song.volume.iter().all(|v| (v - 1.0).abs() < 0.001));
        assert!((loud(audio(song)) - low * 2).abs() < 900, "{game:?} {low} {}", loud(audio(song)));
        assert!(others == after.iter().filter(|s| s.file != song.file).map(&audio).collect::<Vec<_>>());
        // E direto no arquivo de som, pela metade.
        let bank = ff.with_file_name(if game == Game::BlackOps2 { "mod_codrar.all.sabs" } else { "mod_codrar.iwd" });
        let entry = list_archive(&bank, None).unwrap().entries.iter().find(|e| if game == Game::BlackOps2 { e.crc32 == Some(song.id) } else { e.path.contains("minha_musica") }).unwrap().path.clone();
        change(ChangeOptions { archive: bank, louder: vec![(entry, 0.5)], exact: true, ..Default::default() }).unwrap();
        assert!((loud(audio(song)) - low).abs() < 900, "{game:?} {low} {}", loud(audio(song)));
        // Um banco refeito guarda as mudanças.
        add(vec![new(&a, "mais_um", true, false)]).unwrap();
        let last = sounds::list(&ff).unwrap();
        assert_eq!(last.len(), 5);
        let kept = last.iter().find(|s| s.name == "meu_som").unwrap();
        assert!(kept.looping && kept.far == 3000.0 && (kept.volume[0] - 0.2).abs() < 0.001 && (kept.volume[1] - 0.9).abs() < 0.001);
        assert!(list_archive(&ff, None).unwrap().entries.iter().any(|e| e.path.ends_with("maps/um.gsc")));
    }
}

#[test]
fn os_arquivos_de_som_acompanham_as_mudancas() {
    for game in [Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let ff = mod_ff(dir.path(), game);
        let a = tone(dir.path(), "a", 440.0);
        let file = if game == Game::BlackOps2 { "mod_codrar.all.sabl" } else { "mod_codrar.iwd" };
        let vault = tempfile::tempdir().unwrap();
        let version = |n: u32| {
            fs::create_dir_all(vault.path().join(n.to_string())).unwrap();
            vault.path().join(format!("{n}/mod.ff"))
        };
        change(ChangeOptions { archive: ff.clone(), sounds: vec![new(&a, "um", false, true)], into: Some(version(1)), ..Default::default() }).unwrap();
        assert!(!dir.path().join(file).exists() && sounds::list(&ff).unwrap().len() == 1);
        // Outra mudança qualquer leva o som junto.
        write(&dir.path().join("q/maps/dois.gsc"), "main()\n{\n}\n");
        change(ChangeOptions { archive: ff.clone(), inputs: vec![dir.path().join("q/maps")], into: Some(version(2)), ..Default::default() }).unwrap();
        change(ChangeOptions { archive: ff.clone(), sounds: vec![new(&a, "dois", false, true)], into: Some(version(3)), ..Default::default() }).unwrap();
        let (t, c) = quiet();
        apply_package(&ff, false, Some(&version(4)), &t, &c).unwrap();
        assert!(pending::version(&ff).is_none() && dir.path().join(file).is_file());
        assert_eq!(sounds::list(&ff).unwrap().len(), 2);
        assert_eq!(list_archive(&dir.path().join(file), None).unwrap().entries.iter().filter(|e| !e.is_dir).count(), 2);
        assert!(!pending::companions(&version(4)).exists());
        // Nada sobra ao lado do pacote.
        let extra: Vec<String> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".codrar-") || n.ends_with(".com")).collect();
        assert!(extra.is_empty(), "{extra:?}");
    }
}

#[test]
fn projeto_com_sons_novos() {
    assert_eq!(sounds::suggest(Path::new("Música de  Início (1).mp3")), "musica_de_inicio_1");
    assert!(sounds::check_name("ok_1").is_ok() && sounds::check_name("não").is_err() && sounds::check_name("").is_err());
    let (t, c) = quiet();
    for game in [Game::WorldAtWar, Game::BlackOps, Game::BlackOps2] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        write(&root.join("maps/um.gsc"), "main()\n{\n    level.teste = 1;\n}\n");
        tone(&root.join("sons_novos"), "Alô", 440.0);
        tone(&root.join("sons_novos"), "outro", 880.0);
        let mut p = Project { game, name: "mod".into(), output: "pronto".into(), base: None, sounds: Default::default() };
        p.sounds.insert("sons_novos/outro.wav".into(), Voice { name: "troquei".into(), streamed: true, play: Play { placed: false, looping: true, volume: 0.3, near: 0.0, far: 0.0 } });
        p.save(&root).unwrap();
        let p = Project::load(&root).unwrap();
        let b = p.build(&root, &t, &c).unwrap();
        assert!(!b.companions.is_empty() && b.companions.iter().all(|f| f.is_file()), "{game:?}");
        let ff = root.join("pronto/mod.ff");
        let mut list: Vec<(String, bool, bool)> = sounds::list(&ff).unwrap().into_iter().map(|s| (s.name, s.placed, s.looping)).collect();
        list.sort();
        assert_eq!(list, [("alo".into(), true, false), ("troquei".into(), false, true)], "{game:?}");
        // Um projeto que completa este mantém os sons dele, e pode ter só sons.
        let more = dir.path().join("q");
        tone(&more.join("sons_novos"), "terceiro", 660.0);
        let q = Project { game, name: "mod".into(), output: "pronto".into(), base: Some(root.join("pronto")), sounds: Default::default() };
        q.build(&more, &t, &c).unwrap();
        assert_eq!(sounds::list(&more.join("pronto/mod.ff")).unwrap().len(), 3);
        assert!(list_archive(&more.join("pronto/mod.ff"), None).unwrap().entries.iter().any(|e| e.path.ends_with("maps/um.gsc")));
        assert_eq!(sounds::list(&ff).unwrap().len(), 2);
    }
}

#[test]
fn os_bancos_mostram_o_nome_dos_sons_novos() {
    let dir = tempfile::tempdir().unwrap();
    let ff = mod_ff(dir.path(), Game::BlackOps2);
    let a = tone(dir.path(), "a", 440.0);
    change(ChangeOptions { archive: ff.clone(), sounds: vec![new(&a, "aviso_do_teste", false, true)], ..Default::default() }).unwrap();
    let id = sounds::list(&ff).unwrap()[0].id;
    let bank = dir.path().join("mod_codrar.all.sabl");
    let names = |bank: &Path| -> Vec<String> { list_archive(bank, None).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect() };
    let shown = names(&bank);
    assert!(shown.len() == 1 && shown[0].contains("aviso_do_teste") && !shown[0].contains(&format!("{id:08x}")), "{shown:?}");
    // Longe do .ff ninguém sabe o nome, mas o som continua na lista e abre.
    let alone = dir.path().join("longe/mod_codrar.all.sabl");
    write(&alone, fs::read(&bank).unwrap());
    let unnamed = names(&alone);
    assert!(unnamed.len() == 1 && !unnamed[0].contains("aviso_do_teste"), "{unnamed:?}");
    assert_eq!(read_entry(&alone, &unnamed[0], None, 1 << 30).unwrap().0, read_entry(&bank, &shown[0], None, 1 << 30).unwrap().0);
}

#[test]
fn audio_novo_fica_sem_compressao_no_iwd() {
    for game in [Game::WorldAtWar, Game::BlackOps] {
        let dir = tempfile::tempdir().unwrap();
        let ff = mod_ff(dir.path(), game);
        let a = tone(dir.path(), "a", 440.0);
        change(ChangeOptions { archive: ff.clone(), sounds: vec![new(&a, "um", true, false), new(&a, "dois", false, true)], ..Default::default() }).unwrap();
        let list = list_archive(&dir.path().join("mod_codrar.iwd"), None).unwrap();
        let audios: Vec<_> = list.entries.iter().filter(|e| e.path.ends_with(".wav")).collect();
        assert!(!audios.is_empty() && audios.iter().all(|e| e.compressed_size == Some(e.size)), "{game:?} {audios:?}");
    }
}
