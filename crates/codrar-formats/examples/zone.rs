//! Confere o leitor de zonas: zone check <arquivos...> | zone list <arquivo> | zone dump|text <tipo> <arquivo> <pasta>
use codrar_formats::zone::Zone;
use std::{collections::BTreeMap, path::Path, time::Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a[0].as_str() {
        // "read" só confere a leitura; "check" também gera e confere o texto de tudo.
        "check" | "read" => {
            let (mut good, mut bad) = (0, 0);
            for f in &a[1..] {
                let t = Instant::now();
                match Zone::open(Path::new(f), &|_, _| true) {
                    Ok(z) if z.leftover.iter().all(|&n| n == 0) => {
                        let read = t.elapsed();
                        let mut kinds = BTreeMap::<&str, usize>::new();
                        for i in 0..if a[0] == "read" { 0 } else { z.assets.len() } {
                            let (extension, text) = z.text(i);
                            let mut reader = serde_json::Deserializer::from_str(&text);
                            reader.disable_recursion_limit();
                            let valid = extension != "json" || <serde::de::IgnoredAny as serde::Deserialize>::deserialize(&mut reader).is_ok_and(|_| reader.end().is_ok());
                            if text.trim().is_empty() || !valid {
                                println!("ILEGIVEL {f} {}/{}", z.assets[i].kind, z.assets[i].name);
                            }
                            *kinds.entry(z.assets[i].kind).or_default() += text.len();
                        }
                        let big = kinds.iter().max_by_key(|k| k.1);
                        println!("ok {f} {} {read:.1?} json {:.1?} {} MB, maior {big:?}", z.assets.len(), t.elapsed() - read, kinds.values().sum::<usize>() >> 20);
                        good += 1;
                    }
                    Ok(z) => {
                        println!("SOBRA {f} {:?} {}", z.leftover, z.assets.len());
                        bad += 1;
                    }
                    Err(e) => {
                        println!("ERRO {f} {e}");
                        bad += 1;
                    }
                }
            }
            println!("total {good} exatos, {bad} com problema");
        }
        // Os sons citados, um por linha. Com um número a mais, muda um a cada tantos e confere que só eles mudaram.
        "sounds" => {
            use codrar_formats::{fastfile as ff, zone::{Map, Tune}};
            let game = ff::detect(Path::new(&a[1])).unwrap();
            let mut data = ff::inflate(Path::new(&a[1]), &|_, _| true).unwrap();
            let map = Map::open(game, &data).unwrap();
            let all = map.sounds();
            let Some(step) = a.get(2).and_then(|n| n.parse().ok()) else {
                all.iter().for_each(|s| println!("{}|{}|{}|{:08x}|{}|{}|{}|{}|{}|{}|{}", s.bank, s.name, s.file, s.id, s.streamed, s.placed, s.looping, s.volume[0], s.volume[1], s.near, s.far));
                return;
            };
            let mut want = all.clone();
            for s in want.iter_mut().step_by(step) {
                (s.volume, s.near, s.far, s.looping) = ([0.25, 0.75], 33.0, 4444.0, !s.looping);
                map.tune(&mut data, &Tune { at: s.at, name: s.name.clone(), volume: Some(s.volume), distance: Some([s.near, s.far]), looping: Some(s.looping) }).unwrap();
            }
            let new = Map::open(game, &data).unwrap();
            let got = new.sounds();
            let same = |x: &codrar_formats::zone::Sound, y: &codrar_formats::zone::Sound| x.name == y.name && x.file == y.file && x.looping == y.looping && x.near == y.near && x.far == y.far && x.streamed == y.streamed && x.placed == y.placed && x.volume.iter().zip(y.volume).all(|(a, b)| (a - b).abs() < 0.0001);
            // Dois nomes podem usar o mesmo lugar da zona.
            println!("{} sons, {} mudados, {} diferentes do pedido", all.len(), want.len().div_ceil(step), want.iter().zip(&got).filter(|(x, y)| !same(x, y)).count());
            let none = std::collections::HashSet::new();
            let others = (0..map.zone.assets.len()).filter(|&i| !map.zone.assets[i].kind.contains("sound") && !map.zone.same(i, &new.zone, i, &none)).count();
            println!("outros itens mudados: {others} de {}", map.zone.assets.len());
        }
        // Muda o nome de um item de cada tipo por vez e confere que mais nada mudou.
        "rename" => {
            use codrar_formats::{fastfile as ff, zone::NewName};
            let game = ff::detect(Path::new(&a[1])).unwrap();
            let data = ff::inflate(Path::new(&a[1]), &|_, _| true).unwrap();
            let x = Zone::parse(game, &data, &|_, _| true).unwrap();
            let mut kinds = BTreeMap::<&str, Vec<usize>>::new();
            x.assets.iter().enumerate().filter(|(_, a)| !a.reference).for_each(|(i, a)| kinds.entry(a.kind).or_default().push(i));
            let max: usize = a.get(2).map_or(2, |n| n.parse().unwrap());
            for (kind, all) in kinds {
                let (mut good, mut notes) = (0, Vec::new());
                for &i in all.iter().step_by((all.len() / max).max(1)).take(max) {
                    let old = x.assets[i].name.clone();
                    let name = format!("{old}_codrar");
                    match Zone::rename(game, &data, &[NewName { index: i, name: name.clone() }]) {
                        Ok(new) => {
                            let y = Zone::parse(game, &new, &|_, _| true).unwrap();
                            let undo = |s: String| s.replace(&format!("\"{name}\""), &format!("\"{old}\""));
                            let wrong = (0..x.assets.len()).filter(|&j| undo(y.json(j)) != undo(x.json(j))).map(|j| format!("{}/{}", x.assets[j].kind, x.assets[j].name)).take(3).collect::<Vec<_>>();
                            good += 1;
                            if !wrong.is_empty() {
                                notes.push(format!("{old} mudou {wrong:?}"));
                            }
                        }
                        Err(e) => notes.push(format!("{old}: {e}")),
                    }
                }
                println!("{kind}: {good} bons, de {}; {notes:?}", all.len());
            }
        }
        // Confere que dois FastFiles têm os mesmos itens, com o mesmo conteúdo.
        "diff" => {
            let [x, y] = [1, 2].map(|i| Zone::open(Path::new(&a[i]), &|_, _| true).unwrap());
            let index: std::collections::HashMap<_, _> = y.assets.iter().enumerate().map(|(i, b)| ((b.kind, b.reference, b.name.as_str()), i)).collect();
            let order = x.assets.iter().zip(&y.assets).filter(|(a, b)| (a.kind, &a.name, a.reference) != (b.kind, &b.name, b.reference)).count();
            println!("{} itens, {} itens, {order} fora de ordem", x.assets.len(), y.assets.len());
            let mut count = BTreeMap::<(&str, &str), (usize, String)>::new();
            for (i, a) in x.assets.iter().enumerate() {
                let what = match index.get(&(a.kind, a.reference, a.name.as_str())) {
                    None => "falta",
                    Some(&j) if x.json(i) == y.json(j) => "igual",
                    Some(_) => "diferente",
                };
                let e = count.entry((what, a.kind)).or_default();
                e.0 += 1;
                e.1 = a.name.clone();
            }
            count.iter().filter(|(k, _)| k.0 != "igual").for_each(|(k, v)| println!("{k:?} {v:?}"));
            println!("iguais {}", count.iter().filter(|(k, _)| k.0 == "igual").map(|(_, v)| v.0).sum::<usize>());
        }
        "list" => {
            let z = Zone::open(Path::new(&a[1]), &|_, _| true).unwrap();
            z.assets.iter().for_each(|x| println!("{}, {}{}", x.kind, if x.reference { "," } else { "" }, x.name));
        }
        _ => {
            let z = Zone::open(Path::new(&a[2]), &|_, _| true).unwrap();
            for (i, x) in z.assets.iter().enumerate().filter(|(_, x)| a[1] == "*" || x.kind == a[1]) {
                let safe: String = x.name.chars().map(|c| if c.is_alphanumeric() || "_.-".contains(c) { c } else { '_' }).collect();
                let (ext, text) = if a[0] == "text" { z.text(i) } else { ("json", z.json(i)) };
                std::fs::write(Path::new(&a[3]).join(format!("{}~{safe}.{ext}", x.kind)), text).unwrap();
            }
        }
    }
}
