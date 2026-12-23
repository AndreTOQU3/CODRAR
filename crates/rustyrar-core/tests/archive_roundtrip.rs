use rustyrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    PreviewContent, ProgressTracker, RustyRarError, create_archive, extract_archive, list_archive,
    preview_entry, test_archive,
};
use std::fs;
use std::io::Write;
use tempfile::TempDir;

fn seed_sample_tree(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let sub = root.join("project").join("src");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("main.rs"), "fn main() {\n    println!(\"hello rustyrar\");\n}\n").unwrap();
    fs::write(
        root.join("project").join("config.json"),
        "{\"name\":\"rustyrar\",\"threads\":4}\n",
    )
    .unwrap();
    // Create a compressible ~128 KB payload
    let large = "RustyRAR multi-threaded compression benchmark line.\n".repeat(2500);
    fs::write(root.join("project").join("log.txt"), large).unwrap();
    vec![root.join("project")]
}

#[test]
fn zip_roundtrip_and_preview() {
    let tmp = TempDir::new().unwrap();
    let inputs = seed_sample_tree(tmp.path());
    let archive_path = tmp.path().join("bundle.zip");

    let tracker = ProgressTracker::noop("create");
    let cancel = CancelToken::new();
    let summary = create_archive(
        &CreateOptions {
            inputs,
            output_path: archive_path.clone(),
            format: ArchiveFormat::Zip,
            level: CompressionLevel::Normal,
            password: None,
            threads: 4,
        },
        &tracker,
        &cancel,
    )
    .unwrap();
    assert_eq!(summary.files_processed, 3);

    let listing = list_archive(&archive_path, None).unwrap();
    assert_eq!(listing.format, ArchiveFormat::Zip);
    assert_eq!(listing.entry_count, 3);

    let preview = preview_entry(&archive_path, "project/src/main.rs", None).unwrap();
    match preview {
        PreviewContent::Text { text, language, .. } => {
            assert_eq!(language, "rust");
            assert!(text.contains("hello rustyrar"));
        }
        other => panic!("expected text preview, got {other:?}"),
    }

    let out_dir = tmp.path().join("extracted");
    let ex_summary = extract_archive(
        &ExtractOptions {
            archive_path: archive_path.clone(),
            target: ExtractTarget::Custom(out_dir.clone()),
            password: None,
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        4,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap();
    assert_eq!(ex_summary.files_processed, 3);
    assert!(out_dir.join("project/src/main.rs").exists());

    let test_res = test_archive(&archive_path, None, &ProgressTracker::noop("test"), &cancel).unwrap();
    assert!(test_res.ok);
    assert_eq!(test_res.files_tested, 3);
}

#[test]
fn zip_aes256_password_protection() {
    let tmp = TempDir::new().unwrap();
    let inputs = seed_sample_tree(tmp.path());
    let archive_path = tmp.path().join("secret.zip");
    let cancel = CancelToken::new();

    create_archive(
        &CreateOptions {
            inputs,
            output_path: archive_path.clone(),
            format: ArchiveFormat::Zip,
            level: CompressionLevel::Fast,
            password: Some("hunter2-aes256".to_owned()),
            threads: 2,
        },
        &ProgressTracker::noop("create"),
        &cancel,
    )
    .unwrap();

    let out_bad = tmp.path().join("bad");
    let err = extract_archive(
        &ExtractOptions {
            archive_path: archive_path.clone(),
            target: ExtractTarget::Custom(out_bad),
            password: Some("wrong-pw".to_owned()),
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        2,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RustyRarError::InvalidPassword | RustyRarError::PasswordRequired
    ));

    let out_ok = tmp.path().join("ok");
    let ok = extract_archive(
        &ExtractOptions {
            archive_path,
            target: ExtractTarget::Custom(out_ok.clone()),
            password: Some("hunter2-aes256".to_owned()),
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        2,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap();
    assert_eq!(ok.files_processed, 3);
    assert!(out_ok.join("project/config.json").exists());
}

#[test]
fn sevenz_encrypted_and_targz_and_zst_roundtrips() {
    let tmp = TempDir::new().unwrap();
    let inputs = seed_sample_tree(tmp.path());
    let cancel = CancelToken::new();

    // 7z with AES-256
    let sz_path = tmp.path().join("pack.7z");
    create_archive(
        &CreateOptions {
            inputs: inputs.clone(),
            output_path: sz_path.clone(),
            format: ArchiveFormat::SevenZ,
            level: CompressionLevel::Normal,
            password: Some("7z-secret".to_owned()),
            threads: 0,
        },
        &ProgressTracker::noop("create"),
        &cancel,
    )
    .unwrap();

    let sz_out = tmp.path().join("sz_out");
    extract_archive(
        &ExtractOptions {
            archive_path: sz_path,
            target: ExtractTarget::Custom(sz_out.clone()),
            password: Some("7z-secret".to_owned()),
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        0,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap();
    assert!(sz_out.join("project/src/main.rs").exists());

    // .tar.gz
    let tgz_path = tmp.path().join("pack.tar.gz");
    create_archive(
        &CreateOptions {
            inputs,
            output_path: tgz_path.clone(),
            format: ArchiveFormat::TarGz,
            level: CompressionLevel::Maximum,
            password: None,
            threads: 0,
        },
        &ProgressTracker::noop("create"),
        &cancel,
    )
    .unwrap();
    let tgz_out = tmp.path().join("tgz_out");
    extract_archive(
        &ExtractOptions {
            archive_path: tgz_path,
            target: ExtractTarget::Custom(tgz_out.clone()),
            password: None,
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        0,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap();
    assert!(tgz_out.join("project/log.txt").exists());

    // Single-file .zst
    let single_src = tmp.path().join("single.txt");
    fs::write(&single_src, "zstd frame content".repeat(200)).unwrap();
    let zst_path = tmp.path().join("single.txt.zst");
    create_archive(
        &CreateOptions {
            inputs: vec![single_src],
            output_path: zst_path.clone(),
            format: ArchiveFormat::Zst,
            level: CompressionLevel::Fast,
            password: None,
            threads: 2,
        },
        &ProgressTracker::noop("create"),
        &cancel,
    )
    .unwrap();
    let zst_out = tmp.path().join("zst_out");
    extract_archive(
        &ExtractOptions {
            archive_path: zst_path,
            target: ExtractTarget::Custom(zst_out.clone()),
            password: None,
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        2,
        &ProgressTracker::noop("extract"),
        &cancel,
    )
    .unwrap();
    assert!(zst_out.join("single.txt").exists());
}

/// A barra começa em 0, nunca volta e termina em 100, em todos os formatos.
#[test]
fn progress_goes_from_0_to_100() {
    use std::sync::{Arc, Mutex};
    let tmp = TempDir::new().unwrap();
    // Conteúdo que não comprime, para haver vários avisos no caminho.
    let mut x = 1u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    })
    .take(6 << 20)
    .collect();
    let folder = tmp.path().join("dados");
    fs::create_dir_all(&folder).unwrap();
    for i in 0..3 {
        fs::write(folder.join(format!("{i}.bin")), &noise[i << 20..(i + 3) << 20]).unwrap();
    }
    let single = folder.join("0.bin");
    for (name, format) in [
        ("a.zip", ArchiveFormat::Zip),
        ("a.7z", ArchiveFormat::SevenZ),
        ("a.tar", ArchiveFormat::Tar),
        ("a.tar.gz", ArchiveFormat::TarGz),
        ("a.tar.zst", ArchiveFormat::TarZst),
        ("0.bin.zst", ArchiveFormat::Zst),
    ] {
        let one = format == ArchiveFormat::Zst;
        let archive_path = tmp.path().join(name);
        create_archive(
            &CreateOptions {
                inputs: vec![if one { single.clone() } else { folder.clone() }],
                output_path: archive_path.clone(),
                format,
                level: CompressionLevel::Fast,
                password: None,
                threads: 2,
            },
            &ProgressTracker::noop("create"),
            &CancelToken::new(),
        )
        .unwrap();
        // Tudo e, nos pacotes com mais de um arquivo, só um deles.
        for selected in [vec![], vec!["dados/1.bin".to_owned()]] {
            if one && !selected.is_empty() {
                continue;
            }
            let seen = Arc::new(Mutex::new(Vec::new()));
            let log = seen.clone();
            let tracker = ProgressTracker::new("extract", 0, 0, move |e| log.lock().unwrap().push(e.percent));
            extract_archive(
                &ExtractOptions {
                    archive_path: archive_path.clone(),
                    target: ExtractTarget::Custom(tmp.path().join(format!("saida {name} {}", selected.len()))),
                    password: None,
                    selected_entries: selected.clone(),
                    overwrite: true,
                    convert: false,
                    decompile: false,
                },
                2,
                &tracker,
                &CancelToken::new(),
            )
            .unwrap();
            let seen = seen.lock().unwrap();
            assert!(seen.is_sorted(), "{name} {selected:?}: voltou {seen:?}");
            assert!(seen.iter().all(|p| (0.0..=100.0).contains(p)), "{name}: {seen:?}");
            assert_eq!(seen.last(), Some(&100.0), "{name} {selected:?}: {seen:?}");
        }
    }
}

#[test]
fn blocks_zip_slip_malicious_archive() {
    let tmp = TempDir::new().unwrap();
    let evil_zip = tmp.path().join("evil.zip");
    {
        let file = fs::File::create(&evil_zip).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        zw.start_file("../escaped.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"pwned").unwrap();
        zw.finish().unwrap();
    }

    let dest = tmp.path().join("sandbox");
    let cancel = CancelToken::new();
    let res = extract_archive(
        &ExtractOptions {
            archive_path: evil_zip,
            target: ExtractTarget::Custom(dest),
            password: None,
            selected_entries: vec![],
            overwrite: true,
            convert: false,
            decompile: false,
        },
        2,
        &ProgressTracker::noop("extract"),
        &cancel,
    );

    assert!(matches!(res, Err(RustyRarError::UnsafePath { .. })));
    assert!(!tmp.path().join("escaped.txt").exists());
}

#[test]
fn cooperative_cancel_aborts_cleanly() {
    let tmp = TempDir::new().unwrap();
    let inputs = seed_sample_tree(tmp.path());
    let archive_path = tmp.path().join("cancel.zip");
    let cancel = CancelToken::new();
    cancel.cancel();

    let res = create_archive(
        &CreateOptions {
            inputs,
            output_path: archive_path,
            format: ArchiveFormat::Zip,
            level: CompressionLevel::Normal,
            password: None,
            threads: 2,
        },
        &ProgressTracker::noop("create"),
        &cancel,
    );
    assert!(matches!(res, Err(RustyRarError::Cancelled)));
}

#[test]
fn pause_resume_and_eta_snapshot_work() {
    let cancel = CancelToken::new();
    let tracker = ProgressTracker::new("extract", 2, 1024 * 1024 * 10, |_| {});
    tracker.inc_bytes(1024 * 1024 * 2);
    let snap_active = tracker.snapshot();
    assert!(!snap_active.paused);

    cancel.pause();
    tracker.set_paused(true);
    assert!(cancel.is_paused());
    assert!(tracker.snapshot().paused);

    let c2 = cancel.clone();
    let h = std::thread::spawn(move || c2.wait_if_paused());
    std::thread::sleep(std::time::Duration::from_millis(60));
    cancel.resume();
    tracker.set_paused(false);
    assert!(h.join().unwrap().is_ok());
    assert!(!tracker.snapshot().paused);
}

#[test]
fn le_rar_comum_solido_com_senha_e_em_partes() {
    use rars::{ArchiveVersion, Builder};
    let tmp = TempDir::new().unwrap();
    // Dados que não encolhem, para o pacote precisar de várias partes.
    let mut seed = 7u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    })
    .take(90_000)
    .collect();
    let files = [("maps/ação.gsc", "main()\n{\n}\n".repeat(400).into_bytes()), ("ruído.bin", noise), ("fim.txt", b"fim".to_vec())];
    let build = |version, solid, password: Option<&str>, headers, size| {
        let mut b = Builder::new(version).solid(solid).password(password.map(|p| p.as_bytes().to_vec())).header_encryption(headers).volume_size(size);
        for (name, data) in &files {
            b.add_bytes(name.as_bytes().to_vec(), data.clone(), None, None).unwrap();
        }
        b
    };
    let test = |path: &std::path::Path, password: Option<&str>| test_archive(path, password, &ProgressTracker::noop("test"), &CancelToken::new());
    let extract = |path: &std::path::Path, password: Option<&str>, selected: &[&str]| {
        let out = TempDir::new().unwrap();
        extract_archive(
            &ExtractOptions {
                archive_path: path.to_path_buf(),
                target: ExtractTarget::Custom(out.path().to_path_buf()),
                password: password.map(str::to_owned),
                selected_entries: selected.iter().map(|s| (*s).to_owned()).collect(),
                overwrite: false,
                convert: false,
                decompile: false,
            },
            0,
            &ProgressTracker::noop("extract"),
            &CancelToken::new(),
        )
        .map(|_| out)
    };
    for (i, (version, solid, password, headers)) in [
        (ArchiveVersion::Rar50, false, None, false),
        (ArchiveVersion::Rar50, true, None, false),
        (ArchiveVersion::Rar50, false, Some("senha"), false),
        (ArchiveVersion::Rar50, true, Some("senha"), true),
        (ArchiveVersion::Rar40, false, None, false),
        (ArchiveVersion::Rar40, true, Some("senha"), false),
    ]
    .into_iter()
    .enumerate()
    {
        let path = tmp.path().join(format!("{i}.rar"));
        fs::write(&path, build(version, solid, password, headers, None).to_bytes().unwrap()).unwrap();
        assert_eq!(list_archive(&path, password).unwrap().entry_count, 3, "{i}");
        assert_eq!(test(&path, password).unwrap().files_tested, 3, "{i}");
        let out = extract(&path, password, &[]).unwrap();
        for (name, data) in &files {
            assert_eq!(&fs::read(out.path().join(name)).unwrap(), data, "{i} {name}");
        }
        // Um item só: os outros não aparecem no disco, nem pela metade.
        let out = extract(&path, password, &["fim.txt"]).unwrap();
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1, "{i}");
        assert_eq!(rustyrar_core::read_entry(&path, "fim.txt", password, usize::MAX).unwrap().0, b"fim", "{i}");
        if password.is_some() {
            assert!(matches!(extract(&path, None, &[]), Err(RustyRarError::PasswordRequired)), "{i}");
            assert!(extract(&path, Some("outra"), &[]).is_err(), "{i}");
        }
    }

    // Em partes, a partir de qualquer uma delas.
    let parts = build(ArchiveVersion::Rar50, false, None, false, Some(30_000)).build_volumes(None).unwrap();
    assert!(parts.len() > 2);
    for (n, data) in parts.iter().enumerate() {
        fs::write(tmp.path().join(format!("v.part{}.rar", n + 1)), data).unwrap();
    }
    for part in ["v.part1.rar", "v.part2.rar"] {
        let path = tmp.path().join(part);
        assert_eq!(list_archive(&path, None).unwrap().entry_count, 3);
        let out = extract(&path, None, &[]).unwrap();
        assert_eq!(fs::read(out.path().join(files[1].0)).unwrap(), files[1].1);
        assert_eq!(rustyrar_core::read_entry(&path, files[1].0, None, usize::MAX).unwrap().0, files[1].1);
    }

    // Um byte trocado é notado, e o arquivo estragado não fica no disco.
    let path = tmp.path().join("ruim.rar");
    let mut data = build(ArchiveVersion::Rar50, false, None, false, None).to_bytes().unwrap();
    let middle = data.len() / 2;
    data[middle] ^= 0xff;
    fs::write(&path, data).unwrap();
    assert!(test(&path, None).is_err());
    assert!(extract(&path, None, &[]).is_err());
}
