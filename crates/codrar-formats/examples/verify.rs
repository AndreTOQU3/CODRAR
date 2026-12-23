//! Confere os leitores com os arquivos dos jogos: verify <tipo> <passo> <arquivos...>
use codrar_formats::*;
use std::{collections::BTreeMap, path::Path, time::Instant};

/// Quantidade de quadros declarada pelo próprio FLAC.
fn total(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[18..26].try_into().unwrap()) & ((1 << 36) - 1)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let step: usize = a[1].parse().unwrap();
    let t0 = Instant::now();
    let (mut ok, mut errs) = (BTreeMap::<String, usize>::new(), BTreeMap::<String, (usize, String)>::new());
    let mut n = 0usize;
    let mut fail = |m: String, at: String| errs.entry(m).or_insert((0, at)).0 += 1;
    for f in &a[2..] {
        let p = Path::new(f);
        let mut good = |k: String| *ok.entry(k).or_default() += 1;
        match a[0].as_str() {
            "ipak" => match ipak::list(p) {
                Ok(l) => {
                    for e in l.iter().step_by(step) {
                        match ipak::read(p, e).and_then(|b| image::decode(&b)) {
                            Ok(i) => good(i.label),
                            Err(m) => fail(m.to_string(), format!("{f} {:08X}", e.name_hash)),
                        }
                    }
                }
                Err(m) => fail(m.to_string(), f.clone()),
            },
            "sab" => match soundbank::list(p) {
                Ok(l) => {
                    for e in l.iter().step_by(step) {
                        match soundbank::read(p, e).and_then(|b| audio::decode(&b)) {
                            Ok(audio::Audio::Pcm(s)) if s.rate == e.rate && (s.codec == "PCM" && s.samples.len() == e.frames as usize * e.channels as usize || s.codec == "FLAC" && s.samples.len() as u64 == total(&soundbank::read(p, e).unwrap()) * s.channels as u64) => good(s.codec.into()),
                            Ok(_) => fail("contagem diferente".into(), format!("{f} {:08X}", e.id)),
                            Err(m) => fail(m.to_string(), format!("{f} {:08X}", e.id)),
                        }
                    }
                }
                Err(m) => fail(m.to_string(), f.clone()),
            },
            "ff" => match fastfile::inflate(p, &|_, _| true) {
                Ok(z) => {
                    for s in fastfile::sounds(&z) {
                        n += 1;
                        if n % step != 0 { continue; }
                        match s.info.decode(&z[s.offset..s.offset + s.info.size as usize]).and_then(audio::Audio::into_pcm) {
                            Ok(p) if p.samples.len() == s.info.frames as usize * s.info.channels as usize => good(p.codec.into()),
                            Ok(p) => fail(format!("{} contagem diferente", p.codec), format!("{} {} {}", s.name, p.samples.len(), s.info.frames)),
                            Err(m) => fail(m.to_string(), s.name),
                        }
                    }
                }
                Err(m) => fail(m.to_string(), f.clone()),
            },
            // Arquivos soltos: imagem ou som
            _ => {
                let b = std::fs::read(p).unwrap();
                if image::is_image(&b) {
                    match image::decode(&b) {
                        Ok(i) => good(i.label),
                        Err(m) => fail(m.to_string(), f.clone()),
                    }
                } else {
                    match audio::decode(&b).and_then(audio::Audio::into_pcm) {
                        Ok(p) => {
                            if step == 0 { std::fs::write(format!("{f}.pcm.wav"), p.to_wav()).unwrap(); }
                            good(format!("{} {} ch", p.codec, p.channels))
                        }
                        Err(m) => fail(m.to_string(), f.clone()),
                    }
                }
            }
        }
    }
    println!("{:?}\nOK {ok:#?}\nERROS {errs:#?}", t0.elapsed());
}
