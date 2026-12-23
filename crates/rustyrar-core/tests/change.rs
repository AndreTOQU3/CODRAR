//! Inserção de arquivos em pacotes que já existem.
use rustyrar_core::cod::{audio::Pcm, image, iwi, sound};
use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ChangeOptions, ChangeSummary, Existing, ProgressTracker, RustyRarError, create_archive, encode_png,
    apply_package, change_package, extract_archive, list_archive, pending, read_entry, ExtractOptions, ExtractTarget,
};
use std::fs;
use std::path::{Path, PathBuf};

fn create(output: &Path, inputs: Vec<PathBuf>, format: ArchiveFormat, password: Option<&str>) {
    let opts = CreateOptions { inputs, output_path: output.to_path_buf(), format, level: CompressionLevel::Normal, password: password.map(Into::into), threads: 0 };
    create_archive(&opts, &ProgressTracker::noop("create"), &CancelToken::new()).unwrap();
}

fn insert(archive: &Path, inputs: &[&Path], folder: &str, password: Option<&str>) -> Result<ChangeSummary, RustyRarError> {
    let opts = ChangeOptions { archive: archive.into(), inputs: inputs.iter().map(|p| p.to_path_buf()).collect(), folder: folder.into(), password: password.map(Into::into), backup: true, ..Default::default() };
    change_package(&opts, &ProgressTracker::noop("insert"), &CancelToken::new())
}

fn read(archive: &Path, name: &str, password: Option<&str>) -> Vec<u8> {
    read_entry(archive, name, password, usize::MAX - 1).unwrap().0
}

fn files(archive: &Path, password: Option<&str>) -> Vec<String> {
    let mut l: Vec<String> = list_archive(archive, password).unwrap().entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
    l.sort();
    l
}

#[test]
fn insere_e_substitui_em_pacotes_comuns() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    fs::create_dir_all(base.join("pasta")).unwrap();
    fs::write(base.join("um.txt"), "um").unwrap();
    fs::write(base.join("vazio.txt"), "").unwrap();
    fs::write(base.join("pasta/dois.bin"), vec![7u8; 300_000]).unwrap();
    let new = dir.path().join("novos");
    fs::create_dir_all(new.join("arvore/dentro")).unwrap();
    fs::create_dir_all(new.join("arvore/nada")).unwrap();
    fs::write(new.join("dois.bin"), "trocado").unwrap();
    fs::write(new.join("três.txt"), "novo").unwrap();
    fs::write(new.join("arvore/dentro/quatro.txt"), "quatro").unwrap();

    let cases = [
        ("a.zip", ArchiveFormat::Zip, None),
        ("b.zip", ArchiveFormat::Zip, Some("segredo")),
        ("c.7z", ArchiveFormat::SevenZ, None),
        ("d.7z", ArchiveFormat::SevenZ, Some("segredo")),
        ("e.tar", ArchiveFormat::Tar, None),
        ("f.tar.gz", ArchiveFormat::TarGz, None),
        ("g.tar.zst", ArchiveFormat::TarZst, None),
    ];
    for (name, format, pw) in cases {
        let a = dir.path().join(name);
        create(&a, vec![base.clone()], format, pw);
        let original = fs::read(&a).unwrap();
        let s = insert(&a, &[&new.join("dois.bin"), &new.join("três.txt"), &new.join("arvore")], "base/pasta", pw).unwrap();
        assert_eq!((s.replaced, s.added), (1, 2), "{name}");
        let expected = ["base/pasta/arvore/dentro/quatro.txt", "base/pasta/dois.bin", "base/pasta/três.txt", "base/um.txt", "base/vazio.txt"];
        assert_eq!(files(&a, pw), expected, "{name}");
        assert_eq!(read(&a, "base/pasta/dois.bin", pw), b"trocado", "{name}");
        assert_eq!(read(&a, "base/pasta/arvore/dentro/quatro.txt", pw), b"quatro", "{name}");
        assert_eq!(read(&a, "base/um.txt", pw), b"um", "{name}");
        assert_eq!(read(&a, "base/vazio.txt", pw), b"", "{name}");
        assert!(list_archive(&a, pw).unwrap().entries.iter().any(|e| e.is_dir && e.path.trim_end_matches('/') == "base/pasta/arvore/nada"), "{name}");
        // A cópia guarda o primeiro original, mesmo depois de outra mudança.
        let bak = s.backup.unwrap();
        assert_eq!(bak, dir.path().join(format!("{name}.bak")));
        insert(&a, &[&new.join("três.txt")], "", pw).unwrap();
        assert_eq!(fs::read(&bak).unwrap(), original, "{name}");
        assert_eq!(files(&a, pw).len(), 6, "{name}");
    }
    // Sem a senha certa, nada muda.
    for name in ["b.zip", "d.7z"] {
        let a = dir.path().join(name);
        let before = fs::read(&a).unwrap();
        assert!(matches!(insert(&a, &[&new.join("três.txt")], "", None), Err(RustyRarError::PasswordRequired)), "{name}");
        assert!(insert(&a, &[&new.join("três.txt")], "", Some("errada")).is_err(), "{name}");
        assert!(fs::read(&a).unwrap() == before, "{name}");
    }
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("codrar")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn apaga_move_desfaz_e_refaz() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    for (f, text) in [("um.txt", "um"), ("pasta/dois.txt", "dois"), ("pasta/sub/tres.txt", "tres"), ("pasta2/quatro.txt", "quatro")] {
        fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
        fs::write(base.join(f), text).unwrap();
    }
    let new = dir.path().join("dois.txt");
    fs::write(&new, "dois").unwrap();
    let cases = [
        ("a.zip", ArchiveFormat::Zip, None),
        ("b.zip", ArchiveFormat::Zip, Some("segredo")),
        ("c.7z", ArchiveFormat::SevenZ, None),
        ("d.7z", ArchiveFormat::SevenZ, Some("segredo")),
        ("e.tar", ArchiveFormat::Tar, None),
        ("f.tar.gz", ArchiveFormat::TarGz, None),
        ("g.tar.zst", ArchiveFormat::TarZst, None),
    ];
    for (name, format, pw) in cases {
        let a = dir.path().join(name);
        create(&a, vec![base.clone()], format, pw);
        let original = fs::read(&a).unwrap();
        let change = |remove: &[&str], inputs: &[&Path], folder: &str, version: &str| {
            fs::create_dir(dir.path().join(format!("{name}.{version}"))).unwrap();
            let opts = ChangeOptions {
                archive: a.clone(),
                inputs: inputs.iter().map(|p| p.to_path_buf()).collect(),
                remove: remove.iter().map(|r| r.to_string()).collect(),
                folder: folder.into(),
                password: pw.map(Into::into),
                backup: true,
                into: Some(dir.path().join(format!("{name}.{version}")).join(name)),
                ..Default::default()
            };
            change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()).unwrap()
        };
        // Uma pasta sai com tudo o que tem dentro; outra de nome parecido fica.
        let s = change(&["base/pasta", "base/um.txt"], &[], "", "1");
        assert_eq!((s.removed, s.added, s.replaced), (3, 0, 0), "{name}");
        assert!(s.backup.is_none() && s.stamp.is_some());
        assert_eq!(files(&a, pw), ["base/pasta2/quatro.txt"], "{name}");
        assert!(!list_archive(&a, pw).unwrap().entries.iter().any(|e| e.path.trim_end_matches('/') == "base/pasta"), "{name}");
        // Quem lê o pacote vê a mudança, mas o arquivo ainda é o original.
        assert!(fs::read(&a).unwrap() == original && pending::packages().contains(&a), "{name}");
        let first = s.version.unwrap();

        // Desfazer é voltar a ler o original.
        pending::set(&a, None);
        assert_eq!(files(&a, pw).len(), 4, "{name}");
        assert!(pending::version(&a).is_none());

        // Mover: sai de uma pasta e entra na outra na mesma gravação.
        let s = change(&["base/pasta/dois.txt"], &[&new], "base/pasta2", "2");
        assert_eq!((s.removed, s.added, s.replaced), (1, 1, 0), "{name}");
        assert_eq!(files(&a, pw), ["base/pasta/sub/tres.txt", "base/pasta2/dois.txt", "base/pasta2/quatro.txt", "base/um.txt"], "{name}");
        // Outra mudança parte da que ainda não foi aplicada.
        let s = change(&["base/um.txt"], &[], "", "3");
        assert!(s.stamp.is_none());
        let expected = ["base/pasta/sub/tres.txt", "base/pasta2/dois.txt", "base/pasta2/quatro.txt"];
        assert_eq!(files(&a, pw), expected, "{name}");
        assert_eq!(read(&a, "base/pasta2/dois.txt", pw), b"dois", "{name}");
        let out = dir.path().join(format!("{name}.fora"));
        let opts = ExtractOptions { archive_path: a.clone(), target: ExtractTarget::Custom(out.clone()), password: pw.map(Into::into), selected_entries: vec![], overwrite: false, convert: false, decompile: false };
        extract_archive(&opts, 0, &ProgressTracker::noop("extract"), &CancelToken::new()).unwrap();
        assert!(out.join("base/pasta2/dois.txt").exists() && !out.join("base/um.txt").exists());

        // Cancelar não grava nada e a mudança continua por aplicar.
        let old = dir.path().join(format!("{name}.antes"));
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(matches!(apply_package(&a, true, Some(&old), &ProgressTracker::noop("apply"), &cancel), Err(RustyRarError::Cancelled)));
        assert!(fs::read(&a).unwrap() == original && pending::version(&a) == s.version && !old.exists());
        // Aplicar grava no original e guarda o que havia nele.
        let done = apply_package(&a, true, Some(&old), &ProgressTracker::noop("apply"), &CancelToken::new()).unwrap();
        assert!(done.kept && pending::version(&a).is_none());
        assert_eq!(done.backup.clone(), Some(dir.path().join(format!("{name}.bak"))));
        assert!(fs::read(&old).unwrap() == original && fs::read(done.backup.unwrap()).unwrap() == original, "{name}");
        assert!(fs::read(&a).unwrap() == fs::read(s.version.unwrap()).unwrap(), "{name}");
        assert_eq!(files(&a, pw), expected, "{name}");
        // De novo, a cópia .bak continua sendo o primeiro original.
        pending::set(&a, Some(first));
        apply_package(&a, true, None, &ProgressTracker::noop("apply"), &CancelToken::new()).unwrap();
        assert_eq!(files(&a, pw), ["base/pasta2/quatro.txt"], "{name}");
        assert!(fs::read(dir.path().join(format!("{name}.bak"))).unwrap() == original);
        assert!(apply_package(&a, true, None, &ProgressTracker::noop("apply"), &CancelToken::new()).is_err());
    }
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("codrar")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Um tom com essa duração, diferente a cada `seed`.
fn tone(rate: u32, channels: u16, seconds: f32, seed: f32) -> Pcm {
    let n = (rate as f32 * seconds) as usize;
    let samples = (0..n * usize::from(channels)).map(|i| ((i as f32 * 0.02 * seed).sin() * 12000.0) as i16).collect();
    Pcm { rate, channels, samples, codec: "" }
}

/// Um IWD com esses arquivos.
fn iwd(dir: &Path, name: &str, items: &[(&str, Vec<u8>)]) -> PathBuf {
    let base = dir.join(format!("{name}-itens"));
    for (path, data) in items {
        fs::create_dir_all(base.join(path).parent().unwrap()).unwrap();
        fs::write(base.join(path), data).unwrap();
    }
    let zip = dir.join(format!("{name}.zip"));
    create(&zip, fs::read_dir(&base).unwrap().flatten().map(|f| f.path()).collect(), ArchiveFormat::Zip, None);
    let iwd = dir.join(format!("{name}.iwd"));
    fs::rename(zip, &iwd).unwrap();
    iwd
}

#[test]
fn iwd_recebe_sons_no_formato_do_jogo() {
    let dir = tempfile::tempdir().unwrap();
    let game = |bo1: bool, rate, channels, seconds| {
        let pcm = tone(rate, channels, seconds, 1.0);
        let shape = sound::Shape::new(&pcm, 48000);
        let made = sound::Coded::new(pcm, shape).unwrap();
        if bo1 { made.bo1() } else { made.waw(true) }
    };
    let picture = image::Image { width: 16, height: 16, rgba: vec![90; 16 * 16 * 4], label: String::new() };
    let new = tone(44100, 2, 0.5, 3.0);
    fs::write(dir.path().join("tiro.WAV"), new.to_wav()).unwrap();
    fs::write(dir.path().join("novo.wav"), new.to_wav()).unwrap();
    let (shot, fresh) = (dir.path().join("tiro.WAV"), dir.path().join("novo.wav"));
    for (name, bo1, by_sound) in [("waw", false, true), ("bo1", true, true), ("waw2", false, false), ("bo12", true, false)] {
        let mut items = vec![("images/a.iwi", iwi::encode(&picture, if bo1 { 13 } else { 6 }, None).unwrap())];
        if by_sound {
            items = vec![("sound/sfx/Tiro.wav", game(bo1, 22050, 1, 0.2)), ("sound/sfx/outro.wav", game(bo1, 22050, 1, 0.2))];
        }
        let a = iwd(dir.path(), name, &items);
        let s = insert(&a, &[&shot, &fresh], "", None).unwrap();
        assert_eq!((s.replaced, s.added), if by_sound { (1, 1) } else { (0, 2) }, "{name}");
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        let names = if by_sound { vec!["sound/novo.wav", "sound/sfx/Tiro.wav", "sound/sfx/outro.wav"] } else { vec!["images/a.iwi", "sound/novo.wav", "sound/tiro.wav"] };
        assert_eq!(files(&a, None), names, "{name}");
        let shape = |n: &str| {
            let b = read(&a, n, None);
            assert!(if bo1 { sound::is_bo1(&b) } else { sound::is_waw(&b) }, "{name} {n}");
            let p = sound::read(&b, "wav").unwrap();
            assert!((p.samples.len() as f32 / f32::from(p.channels) / p.rate as f32 - 0.5).abs() < 0.02, "{name} {n}");
            // A taxa muda um pouco para o som ocupar blocos inteiros, como nos arquivos do jogo.
            ([22050, 44100].into_iter().find(|r| p.rate.abs_diff(*r) * 20 < *r), p.channels)
        };
        // Um som que já existe continua com a taxa e os canais que o jogo espera; um novo entra com os dele.
        assert_eq!(shape("sound/novo.wav"), (Some(44100), 2), "{name}");
        if by_sound {
            assert_eq!(shape("sound/sfx/Tiro.wav"), (Some(22050), 1), "{name}");
            assert!(read(&a, "sound/sfx/outro.wav", None) == items[1].1);
        }
        // Um som que já está no formato do jogo entra como está.
        let ready = dir.path().join("pronto.wav");
        fs::write(&ready, game(bo1, 32000, 1, 0.1)).unwrap();
        insert(&a, &[&ready], "", None).unwrap();
        assert!(read(&a, "sound/pronto.wav", None) == fs::read(&ready).unwrap(), "{name}");
        // Um arquivo que não é som é recusado sem mudar o pacote.
        let before = fs::read(&a).unwrap();
        fs::write(&ready, "isto não é som").unwrap();
        assert!(insert(&a, &[&ready], "", None).unwrap_err().to_string().contains("pronto.wav"));
        assert!(fs::read(&a).unwrap() == before);
    }
    // Num ZIP comum, nada é convertido.
    let zip = dir.path().join("comum.zip");
    create(&zip, vec![shot.clone()], ArchiveFormat::Zip, None);
    insert(&zip, &[&fresh], "", None).unwrap();
    assert!(read(&zip, "novo.wav", None) == new.to_wav());
}

#[test]
fn iwd_recebe_imagens_comuns() {
    let dir = tempfile::tempdir().unwrap();
    let picture = image::Image { width: 16, height: 16, rgba: vec![90; 16 * 16 * 4], label: String::new() };
    let a = iwd(dir.path(), "mod", &[("images/foto.iwi", iwi::encode(&picture, 13, None).unwrap())]);
    let new = ::image::RgbImage::from_fn(32, 16, |x, y| ::image::Rgb([200, (x / 8) as u8 * 60, (y / 8) as u8 * 100]));
    for ext in ["jpg", "jpeg", "bmp", "tga", "gif", "webp", "tif", "tiff", "png"] {
        let f = dir.path().join(format!("foto.{ext}"));
        ::image::DynamicImage::ImageRgb8(new.clone()).save(&f).unwrap();
        let s = insert(&a, &[&f], "", None).unwrap();
        assert_eq!((s.replaced, s.added), (1, 0), "{ext}");
        let data = read(&a, "images/foto.iwi", None);
        let back = image::decode(&data).unwrap();
        assert_eq!((iwi::version(&data), back.width, back.height), (Some(13), 32, 16), "{ext}");
        assert!(back.rgba.chunks(4).zip(new.pixels()).all(|(a, b)| a.iter().zip(&b.0).all(|(x, y)| x.abs_diff(*y) < 40)), "{ext}");
        assert_eq!(files(&a, None).len(), 1);
    }
}

/// Vários itens entram juntos, cada um no seu caminho exato.
#[test]
fn grava_varios_itens_no_caminho_exato() {
    let dir = tempfile::tempdir().unwrap();
    let a = iwd(dir.path(), "z", &[("raiz.cfg", b"velho".to_vec()), ("ui/raiz.cfg", b"velho".to_vec()), ("ui/B.cfg", b"velho".to_vec()), ("maps/c.gsc", b"velho".to_vec())]);
    let names = files(&a, None);
    let new = |i: usize, name: &str| {
        let file = dir.path().join(format!("{i}.txt"));
        fs::write(&file, format!("novo {i}")).unwrap();
        (file, name.to_owned())
    };
    let placed = vec![new(0, "raiz.cfg"), new(1, "ui/raiz.cfg"), new(2, "maps/c.gsc")];
    let opts = ChangeOptions { archive: a.clone(), placed, exact: true, existing: Existing::Replace, ..Default::default() };
    let s = change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()).unwrap();
    assert_eq!((s.replaced, s.added, files(&a, None)), (3, 0, names));
    for (name, text) in [("raiz.cfg", "novo 0"), ("ui/raiz.cfg", "novo 1"), ("ui/B.cfg", "velho"), ("maps/c.gsc", "novo 2")] {
        assert_eq!(String::from_utf8(read(&a, name, None)).unwrap(), text, "{name}");
    }
    // Um caminho que sairia do pacote é recusado, sem mudar nada.
    let before = fs::read(&a).unwrap();
    let opts = ChangeOptions { placed: vec![new(3, "../fora.cfg")], ..opts };
    assert!(change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()).is_err() && fs::read(&a).unwrap() == before);
}

#[test]
fn compila_scripts_onde_os_outros_sao_compilados() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    let text = "main()\r\n{\r\n    level.teste = 1;\r\n}\r\n";
    let old = rustyrar_core::gsc::compile_all(&[("maps/mp/velho.gsc".into(), text.as_bytes().to_vec())], &cancel).unwrap().remove(0);
    let (new, other) = (dir.path().join("velho.gsc"), dir.path().join("outro.csc"));
    fs::write(&new, text.replace('1', "2")).unwrap();
    fs::write(&other, text).unwrap();
    let a = iwd(dir.path(), "bo2", &[("maps/mp/velho.gsc", old.clone())]);
    let s = insert(&a, &[&new, &other], "maps/mp", None).unwrap();
    assert_eq!((s.replaced, s.added), (1, 1));
    for name in ["maps/mp/velho.gsc", "maps/mp/outro.csc"] {
        let data = read(&a, name, None);
        assert!(rustyrar_core::gsc::is_compiled(&data) && data != old, "{name}");
        assert!(String::from_utf8_lossy(&rustyrar_core::gsc::decompile(name, &data).unwrap()).contains("level.teste"), "{name}");
    }
    // Um erro no script diz onde está e não muda o pacote.
    let before = fs::read(&a).unwrap();
    fs::write(&new, "main() { level.teste = ; }").unwrap();
    assert!(insert(&a, &[&new], "maps/mp", None).is_err());
    assert!(fs::read(&a).unwrap() == before);
    // Onde os scripts são texto, como no WaW e no BO1, eles continuam texto.
    fs::write(&new, text).unwrap();
    let b = iwd(dir.path(), "bo1", &[("maps/mp/velho.gsc", b"main() {}".to_vec())]);
    insert(&b, &[&new, &other], "maps/mp", None).unwrap();
    assert!(read(&b, "maps/mp/velho.gsc", None) == text.as_bytes() && read(&b, "maps/mp/outro.csc", None) == text.as_bytes());
}

#[test]
fn iwd_recebe_imagens_no_formato_do_jogo() {
    let dir = tempfile::tempdir().unwrap();
    let picture = |w: usize, h: usize, seed: usize| image::Image { width: w, height: h, rgba: (0..w * h).flat_map(|i| [(i * seed) as u8, (i / w) as u8, 40, 255]).collect(), label: String::new() };
    let images = dir.path().join("images");
    fs::create_dir(&images).unwrap();
    fs::write(images.join("Foto.iwi"), iwi::encode(&picture(16, 16, 3), 13, None).unwrap()).unwrap();
    let zip = dir.path().join("mod.zip");
    create(&zip, vec![images], ArchiveFormat::Zip, None);
    let iwd = dir.path().join("mod.iwd");
    fs::rename(zip, &iwd).unwrap();

    let new = picture(32, 16, 5);
    let (same, other) = (dir.path().join("foto.png"), dir.path().join("outra.png"));
    fs::write(&same, encode_png(&new).unwrap()).unwrap();
    fs::write(&other, encode_png(&new).unwrap()).unwrap();
    let s = insert(&iwd, &[&same, &other], "", None).unwrap();
    assert_eq!((s.replaced, s.added), (1, 1));
    assert_eq!(files(&iwd, None), ["images/Foto.iwi", "images/outra.iwi"]);
    for name in ["images/Foto.iwi", "images/outra.iwi"] {
        let data = read(&iwd, name, None);
        assert_eq!(iwi::version(&data), Some(13));
        let back = image::decode(&data).unwrap();
        assert_eq!((back.width, back.height), (32, 16));
        assert!(back.rgba == new.rgba, "{name}");
    }
}

#[test]
fn iwd_acha_o_item_pelo_nome() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("sound");
    for (f, text) in [("a/Tiro.txt", "um"), ("a/eco.txt", "dois"), ("b/eco.txt", "tres")] {
        fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
        fs::write(base.join(f), text).unwrap();
    }
    let zip = dir.path().join("mod.zip");
    create(&zip, vec![base], ArchiveFormat::Zip, None);
    let iwd = dir.path().join("mod.iwd");
    fs::rename(zip, &iwd).unwrap();
    let new = |name: &str| {
        let p = dir.path().join(name);
        fs::write(&p, "novo").unwrap();
        p
    };
    let s = insert(&iwd, &[&new("tiro.txt"), &new("outro.txt")], "", None).unwrap();
    assert_eq!((s.replaced, s.added), (1, 1));
    assert_eq!(files(&iwd, None), ["outro.txt", "sound/a/Tiro.txt", "sound/a/eco.txt", "sound/b/eco.txt"]);
    assert_eq!(read(&iwd, "sound/a/Tiro.txt", None), b"novo");
    // Dois itens com o mesmo nome: só a pasta aberta decide.
    let before = fs::read(&iwd).unwrap();
    assert!(insert(&iwd, &[&new("eco.txt")], "", None).unwrap_err().to_string().contains("eco.txt"));
    assert!(fs::read(&iwd).unwrap() == before);
    insert(&iwd, &[&new("eco.txt")], "sound/b", None).unwrap();
    assert_eq!((read(&iwd, "sound/a/eco.txt", None), read(&iwd, "sound/b/eco.txt", None)), (b"dois".to_vec(), b"novo".to_vec()));
    // Colar na raiz do próprio pacote cria outro item, em vez de trocar o que tem o mesmo nome.
    let opts = ChangeOptions { archive: iwd.clone(), inputs: vec![new("tiro.txt")], exact: true, ..Default::default() };
    let s = change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()).unwrap();
    assert_eq!((s.replaced, s.added), (0, 1));
    assert!(files(&iwd, None).contains(&"tiro.txt".into()));
}

#[test]
fn recusa_sem_mudar_o_pacote() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("x.txt");
    fs::write(&file, "x").unwrap();
    let a = dir.path().join("a.zip");
    create(&a, vec![file.clone()], ArchiveFormat::Zip, None);
    let before = fs::read(&a).unwrap();
    assert!(insert(&a, &[&a], "", None).is_err());
    assert!(insert(&a, &[&file], "../fora", None).is_err());
    assert!(insert(&a, &[&dir.path().join("nao_existe")], "", None).is_err());
    let cancel = CancelToken::new();
    cancel.cancel();
    let opts = ChangeOptions { archive: a.clone(), inputs: vec![file.clone()], backup: true, ..Default::default() };
    assert!(matches!(change_package(&opts, &ProgressTracker::noop("insert"), &cancel), Err(RustyRarError::Cancelled)));
    assert!(fs::read(&a).unwrap() == before);
    let gz = dir.path().join("x.txt.gz");
    create(&gz, vec![file.clone()], ArchiveFormat::Gz, None);
    assert!(insert(&gz, &[&file], "", None).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn pergunta_antes_de_substituir() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base");
    for f in ["a/um.txt", "a/dois.txt", "b/a/um.txt", "b/tres.txt"] {
        fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
        fs::write(base.join(f), format!("velho {f}")).unwrap();
    }
    let new = dir.path().join("novos/a");
    fs::create_dir_all(&new).unwrap();
    fs::write(new.join("um.txt"), "novo um").unwrap();
    fs::write(new.join("dois.txt"), "novo dois").unwrap();
    fs::create_dir(new.join("vazia")).unwrap();
    let old = ["base/a/dois.txt", "base/a/um.txt", "base/b/a/um.txt", "base/b/tres.txt"];
    let cases = [
        ("a.zip", ArchiveFormat::Zip, None),
        ("b.zip", ArchiveFormat::Zip, Some("segredo")),
        ("c.7z", ArchiveFormat::SevenZ, None),
        ("d.7z", ArchiveFormat::SevenZ, Some("segredo")),
        ("e.tar", ArchiveFormat::Tar, None),
        ("f.tar.gz", ArchiveFormat::TarGz, None),
        ("g.tar.zst", ArchiveFormat::TarZst, None),
    ];
    for (name, format, pw) in cases {
        let a = dir.path().join(name);
        create(&a, vec![base.clone()], format, pw);
        let original = fs::read(&a).unwrap();
        let change = |existing, folder: &str, more: ChangeOptions| {
            let opts = ChangeOptions { archive: a.clone(), inputs: vec![new.clone()], existing, folder: folder.into(), password: pw.map(Into::into), ..more };
            change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new())
        };
        let ask = |folder: &str| match change(Existing::Ask, folder, Default::default()) {
            Err(RustyRarError::Replaces { names, others }) => (names, others),
            r => panic!("{name}: {r:?}"),
        };
        // A pergunta diz os nomes e não muda nada.
        assert_eq!(ask("base/b"), (vec!["base/b/a/um.txt".into()], true), "{name}");
        assert_eq!(ask("base"), (vec!["base/a/dois.txt".into(), "base/a/um.txt".into()], false), "{name}");
        assert!(fs::read(&a).unwrap() == original, "{name}");

        // Pular insere só o que falta.
        let s = change(Existing::Skip, "base/b", Default::default()).unwrap();
        assert_eq!((s.added, s.replaced, s.skipped), (1, 0, vec![new.join("um.txt")]), "{name}");
        assert_eq!((read(&a, "base/b/a/um.txt", pw), read(&a, "base/b/a/dois.txt", pw)), (b"velho b/a/um.txt".to_vec(), b"novo dois".to_vec()), "{name}");
        fs::write(&a, &original).unwrap();

        // Ao mover a pasta, o que foi pulado continua onde estava.
        let moving = || ChangeOptions { remove: vec!["base/a".into()], moved: vec![(new.clone(), "base/a".into())], exact: true, ..Default::default() };
        let s = change(Existing::Skip, "base/b", moving()).unwrap();
        assert_eq!((s.added, s.replaced, s.removed, s.skipped.len()), (1, 0, 1, 1), "{name}");
        assert_eq!(files(&a, pw), ["base/a/um.txt", "base/b/a/dois.txt", "base/b/a/um.txt", "base/b/tres.txt"], "{name}");
        assert_eq!((read(&a, "base/a/um.txt", pw), read(&a, "base/b/a/um.txt", pw)), (b"velho a/um.txt".to_vec(), b"velho b/a/um.txt".to_vec()), "{name}");
        fs::write(&a, &original).unwrap();

        // Trocar mesmo, e sem nomes repetidos não há pergunta.
        let s = change(Existing::Replace, "base/b", moving()).unwrap();
        assert_eq!((s.added, s.replaced, s.removed), (1, 1, 2), "{name}");
        assert_eq!(files(&a, pw), ["base/b/a/dois.txt", "base/b/a/um.txt", "base/b/tres.txt"], "{name}");
        fs::write(&a, &original).unwrap();
        assert_eq!(change(Existing::Ask, "outra", Default::default()).unwrap().added, 2, "{name}");
        assert_eq!(files(&a, pw).len(), old.len() + 2, "{name}");
    }
}

#[test]
fn iwd_pergunta_pelo_nome_que_o_item_tem_no_pacote() {
    let dir = tempfile::tempdir().unwrap();
    let images = dir.path().join("images");
    fs::create_dir(&images).unwrap();
    let picture = image::Image { width: 16, height: 16, rgba: vec![90; 16 * 16 * 4], label: String::new() };
    fs::write(images.join("Foto.iwi"), iwi::encode(&picture, 13, None).unwrap()).unwrap();
    let zip = dir.path().join("mod.zip");
    create(&zip, vec![images], ArchiveFormat::Zip, None);
    let iwd = dir.path().join("mod.iwd");
    fs::rename(zip, &iwd).unwrap();
    let png = dir.path().join("foto.png");
    fs::write(&png, encode_png(&picture).unwrap()).unwrap();
    let before = fs::read(&iwd).unwrap();
    for folder in ["", "images"] {
        let opts = ChangeOptions { archive: iwd.clone(), inputs: vec![png.clone()], folder: folder.into(), existing: Existing::Ask, ..Default::default() };
        match change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()) {
            Err(RustyRarError::Replaces { names, others }) => assert_eq!((names, others), (vec!["images/Foto.iwi".into()], false)),
            r => panic!("{r:?}"),
        }
    }
    let opts = ChangeOptions { archive: iwd.clone(), inputs: vec![png.clone()], existing: Existing::Skip, ..Default::default() };
    let s = change_package(&opts, &ProgressTracker::noop("change"), &CancelToken::new()).unwrap();
    assert_eq!((s.added, s.replaced, s.skipped), (0, 0, vec![png]));
    assert!(fs::read(&iwd).unwrap() == before);
}

#[test]
fn diz_onde_um_arquivo_novo_fica() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("a.txt");
    fs::write(&text, "a").unwrap();
    let zip = dir.path().join("mod.zip");
    create(&zip, vec![text], ArchiveFormat::Zip, None);
    for (folder, path) in [("", "b/novo.gsc"), ("maps/mp", "maps/mp/b/novo.gsc")] {
        let new = rustyrar_core::change::new_item(&zip, folder, "b/novo.gsc").unwrap();
        assert_eq!((new.path.as_str(), new.empty, new.many), (path, true, false));
    }
    assert!(rustyrar_core::change::rewritable(&zip, "a.txt").is_ok());
}

#[test]
fn extrai_scripts_em_texto_sem_o_cabecalho_do_descompilador() {
    let dir = tempfile::tempdir().unwrap();
    let head = "// T6 GSC SOURCE\n// Decompiled by https://github.com/xensik/gsc-tool\n";
    let script = dir.path().join("a.gsc");
    fs::write(&script, format!("{head}main()\n{{\n}}\n")).unwrap();
    let zip = dir.path().join("mod.zip");
    create(&zip, vec![script], ArchiveFormat::Zip, None);
    for (decompile, text) in [(true, "main()\n{\n}\n".to_owned()), (false, format!("{head}main()\n{{\n}}\n"))] {
        let out = dir.path().join(decompile.to_string());
        let opts = ExtractOptions { archive_path: zip.clone(), target: ExtractTarget::Custom(out.clone()), password: None, selected_entries: vec![], overwrite: true, convert: false, decompile };
        extract_archive(&opts, 0, &ProgressTracker::noop("extract"), &CancelToken::new()).unwrap();
        assert_eq!(fs::read_to_string(out.join("a.gsc")).unwrap(), text);
    }
}
