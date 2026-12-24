//! A lista de sons de um FF: mudar como cada um toca e criar os que ainda não existem. No BO2 os áudios novos ficam num
//! banco à parte, e no WaW e no BO1 num .iwd. Esses arquivos acompanham o FF.
use super::*;
use crate::change::{ChangeOptions, change_package};
use crate::pending;
use crate::sounds::{NewSound, check_name};
use codrar_formats::{names, soundbank, zone::{Alias, Map, Sound, Tune, voices}};

/// Fim do nome dos bancos que o CODRAR cria.
const BANK: &str = "_codrar.all";
/// Pasta dos áudios novos, dentro da pasta `sound`.
const FOLDER: &str = "codrar/";

const COLUMNS: &str = "Name,FileSource,Secondary,Storage,Bus,VolumeGroup,DuckGroup,Duck,ReverbSend,CenterSend,VolMin,VolMax,DistMin,DistMaxDry,DistMaxWet,DryMinCurve,DryMaxCurve,WetMinCurve,WetMaxCurve,LimitCount,EntityLimitCount,LimitType,EntityLimitType,PitchMin,PitchMax,PriorityMin,PriorityMax,PriorityThresholdMin,PriorityThresholdMax,PanType,Pan,Looping,RandomizeType,Probability,StartDelay,EnvelopMin,EnvelopMax,EnvelopPercent,OcclusionLevel,IsBig,DistanceLpf,FluxType,FluxTime,Subtitle,Doppler,ContextType,ContextValue,Timescale,IsMusic,IsCinematic,FadeIn,FadeOut,Pauseable,StopOnEntDeath,StopOnPlay,DopplerScale,FutzPatch,VoiceLimit,IgnoreMaxDist,NeverPlayTwice";

/// Um som do banco do BO2 na tabela que o Linker lê.
fn row(s: &Sound) -> String {
    // O Linker corta em vez de arredondar: meio passo a mais devolve o mesmo número.
    let volume = s.volume.map(|v| ((v * 65535.0).round() + 0.5) / 65535.0).map(|v| if v <= 0.00002 { 0.0 } else { (100.0 + 20.0 * v.log10()).min(100.0) });
    let storage = if s.streamed { "streamed" } else { "loaded" };
    let (pan, reverb) = if s.placed { ("3d", 80) } else { ("2d", 0) };
    let looping = if s.looping { "looping" } else { "nonlooping" };
    format!(
        "{},{},,{storage},bus_fx,grp_ambience,snp_never_duck,,{reverb},0,{},{},{},{},{},allon,default,allon,default,8,8,priority,oldest,0,0,70,70,0.25,1,{pan},default,{looping},,1,0,0,0,0,0.25,no,yes,none,0,,no,,,yes,no,no,0,0,yes,no,,0,,no,no,no",
        s.name, s.file, volume[0], volume[1], s.near, s.far, s.far
    )
}

impl FastFile {
    fn map(&self) -> Result<(Vec<u8>, Map), RustyRarError> {
        let data = ff::inflate(&self.path, &|_, _| true)?;
        let map = Map::open(self.game, &data)?;
        Ok((data, map))
    }

    pub(in crate::formats) fn sounds(&self) -> Result<Vec<Sound>, RustyRarError> {
        Ok(self.map()?.1.sounds())
    }

    /// Um arquivo que fica ao lado do FF. Se ele tem mudanças por aplicar, não dá para gravar por cima.
    pub(super) fn beside(&self, name: &str) -> Result<Option<PathBuf>, RustyRarError> {
        let path = pending::original(&self.path);
        if pending::version(&path.with_file_name(name)).is_some() {
            return other(t!("O pacote {name} tem mudanças que ainda não foram aplicadas. Aplique ou descarte essas mudanças primeiro.", "The package {name} has changes that were not applied yet. Apply or discard those changes first."));
        }
        Ok(Some(pending::neighbor(&path, name)).filter(|p| p.is_file()))
    }

    /// Muda como alguns sons tocam, direto na zona.
    pub(in crate::formats) fn tune(&self, job: &Job, tunes: &[Tune]) -> Result<Report, RustyRarError> {
        let mut report = Report { replaced: tunes.len() as u64, ..Report::default() };
        job.tracker.stage(0.0, 0.3);
        let (mut data, map) = self.map()?;
        let old = map.sounds();
        // Na lista, o volume vai até 100%. Daí para cima, é o próprio áudio que fica mais alto.
        let mut boosts: BTreeMap<String, HashMap<String, f32>> = BTreeMap::new();
        for t in tunes {
            job.cancel.check()?;
            let mut t = t.clone();
            if let Some(v) = t.volume.as_mut().filter(|v| v[1] > 1.0) {
                let top = v[1];
                *v = v.map(|x| x / top);
                if let Some(s) = old.iter().find(|s| s.at == t.at) {
                    let (name, key) = if self.game == ff::Game::BlackOps2 { (bank_file(s), s.id.to_string()) } else { (format!("{}_codrar.iwd", file_stem(&pending::original(&self.path))), format!("sound/{}", inside(&s.file))) };
                    let g = boosts.entry(name).or_default().entry(key).or_insert(top);
                    *g = g.max(top);
                }
            }
            map.tune(&mut data, &t)?;
        }
        if self.game == ff::Game::BlackOps2 {
            // Nos arquivos de som do BO2, cada áudio também diz se repete.
            let mut files: BTreeMap<String, HashMap<u32, bool>> = BTreeMap::new();
            for t in tunes {
                if let Some((s, on)) = old.iter().find(|s| s.at == t.at).zip(t.looping).filter(|(s, on)| s.looping != *on) {
                    files.entry(bank_file(s)).or_default().insert(s.id, on);
                }
            }
            for name in boosts.keys() {
                files.entry(name.clone()).or_default();
            }
            for (name, loops) in files {
                let louder: HashMap<u32, f32> = boosts.get(&name).into_iter().flatten().filter_map(|(k, g)| Some((k.parse().ok()?, *g))).collect();
                let from = self.beside(&name)?.filter(|p| soundbank::list(p).is_ok_and(|l| l.iter().any(|e| loops.contains_key(&e.id)) || louder.keys().all(|id| l.iter().any(|e| e.id == *id)) && !louder.is_empty()));
                let Some(from) = from else {
                    if !louder.is_empty() {
                        return other(far(&name));
                    }
                    report.note(t!(
                        "O áudio deste som não está em {name} ao lado do .ff, então a repetição mudou só na lista de sons do .ff.",
                        "The audio of this sound is not in {name} next to the .ff, so looping changed only in the sound list of the .ff."
                    ));
                    continue;
                };
                let to = pending::companions(job.out).join(&name);
                fs::create_dir_all(to.parent().unwrap_or(job.out))?;
                let mut items = HashMap::new();
                for (i, e) in soundbank::list(&from)?.iter().enumerate() {
                    if let Some(g) = louder.get(&e.id) {
                        items.insert(i, codrar_formats::audio::decode(&soundbank::read(&from, e)?)?.into_pcm()?.louder(*g));
                    }
                }
                if items.is_empty() {
                    fs::copy(&from, &to)?;
                } else {
                    soundbank::replace(&from, &to, items, &|_, _| !job.cancel.is_cancelled())?;
                }
                soundbank::set_looping(&to, &loops)?;
                report.note(carried(&[name]));
            }
        } else {
            for (name, louder) in &boosts {
                let from = self.beside(name)?.ok_or_else(|| RustyRarError::Other(far(name)))?;
                let known: HashMap<String, String> = zip_fmt::names(&from)?.into_iter().map(|n| (n.to_lowercase(), n)).collect();
                let louder = louder.iter().map(|(k, g)| Some((known.get(&k.to_lowercase())?.clone(), *g))).collect::<Option<Vec<_>>>().ok_or_else(|| RustyRarError::Other(far(name)))?;
                let to = pending::companions(job.out).join(name);
                fs::create_dir_all(to.parent().unwrap_or(job.out))?;
                fs::copy(&from, &to)?;
                change_package(&ChangeOptions { archive: to, louder, exact: true, game: Some(self.game), ..Default::default() }, &ProgressTracker::noop("iwd"), job.cancel)?;
                report.note(carried(std::slice::from_ref(name)));
            }
        }
        if !boosts.is_empty() {
            report.note(tr(
                "Acima de 100%, o próprio áudio ficou mais alto. Por isso a lista mostra 100% para ele daqui em diante.",
                "Above 100%, the audio itself was made louder. That is why the list shows 100% for it from now on.",
            ));
        }
        self.save(job, data, &mut report)?;
        Ok(report)
    }

    /// Cria sons que ainda não existem no jogo.
    pub(in crate::formats) fn add_sounds(&self, job: &Job, new: &[NewSound]) -> Result<Report, RustyRarError> {
        let mut report = Report::default();
        let (bo2, waw) = (self.game == ff::Game::BlackOps2, self.game == ff::Game::WorldAtWar);
        let (data, map) = self.map()?;
        let (zone, now) = (&map.zone, map.sounds());
        let stem = file_stem(job.path);
        let index = |kind: &str, name: &dyn Fn(&str) -> bool| zone.assets.iter().position(|a| !a.reference && a.kind == kind && name(&a.name));
        let at = index("soundbank", &|n| n.ends_with(BANK));
        let bank = at.map_or_else(|| format!("{}{BANK}", stem.to_lowercase()), |i| zone.assets[i].name.clone());
        // Só os que o CODRAR criou dão lugar a outro de mesmo nome.
        let own = |s: &Sound| if waw { s.file.starts_with(FOLDER) } else { s.bank == bank };
        let (mut old, others): (Vec<Sound>, Vec<Sound>) = now.into_iter().partition(own);

        let mut count: HashMap<String, usize> = HashMap::new();
        let mut made: Vec<Sound> = Vec::new();
        for s in new {
            check_name(&s.name)?;
            if let Some(o) = others.iter().find(|o| o.name.eq_ignore_ascii_case(&s.name)) {
                return other(t!("Este .ff já tem um som chamado {}. Dê outro nome ao novo.", "This .ff already has a sound named {}. Give the new one another name.", o.name));
            }
            let lower = s.name.to_lowercase();
            // Para o jogo tanto faz a letra maiúscula: vale o nome que já estava lá.
            let name = old.iter().chain(&made).find(|o| o.name.eq_ignore_ascii_case(&s.name)).map_or(&s.name, |o| &o.name).clone();
            let n = count.entry(lower.clone()).or_default();
            *n += 1;
            let part = if *n == 1 { String::new() } else { format!(".{n}") };
            let file = format!("{}{FOLDER}{lower}{part}.{}", if waw { "" } else { "sound/" }, if bo2 && s.streamed { "flac" } else { "wav" });
            let p = &s.play;
            made.push(Sound {
                at: [0; 3],
                bank: if waw { String::new() } else { bank.clone() },
                name,
                id: names::code(&file),
                file,
                streamed: s.streamed || !bo2,
                placed: p.placed,
                looping: p.looping,
                // Acima de 1, é o próprio áudio que fica mais alto.
                volume: [p.volume.clamp(0.0, 1.0); 2],
                near: if p.placed { p.near.clamp(0.0, 65000.0).round() } else { 0.0 },
                far: if p.placed { p.far.clamp(p.near + 1.0, 65535.0).round() } else { 0.0 },
            });
            report.count(old.iter().any(|o| o.name.eq_ignore_ascii_case(&s.name)));
        }
        old.retain(|o| !count.contains_key(&o.name.to_lowercase()));

        let work = TempDir::new()?;
        let raw = work.path().join("raw");
        let side = pending::companions(job.out);
        fs::create_dir_all(&raw)?;
        fs::create_dir_all(&side)?;
        job.tracker.set_current_file(tr("Convertendo os áudios", "Converting the audio files"));
        let write = |rel: &str, data: &[u8]| -> Result<PathBuf, RustyRarError> {
            let to = raw.join(rel);
            fs::create_dir_all(to.parent().unwrap_or(&raw))?;
            fs::write(&to, data)?;
            Ok(to)
        };
        let placed: Vec<(PathBuf, String)> = new
            .par_iter()
            .zip(&made)
            .map(|(s, m)| {
                job.cancel.check()?;
                let shown = s.file.file_name().unwrap_or_default().to_string_lossy();
                let pcm = to_pcm(&shown, &fs::read(&s.file)?)?;
                // De um lugar só do mapa, o som sai por um canal só.
                let channels = if m.placed { 1 } else { pcm.channels.clamp(1, 2) };
                let rate = if bo2 { 48000 } else { pcm.rate };
                let mut pcm = pcm.convert(rate, channels);
                if s.play.volume > 1.0 {
                    pcm = pcm.louder(s.play.volume);
                }
                if pcm.samples.is_empty() {
                    return other(t!("{shown} não tem som nenhum.", "{shown} has no sound in it."));
                }
                let data = if m.file.ends_with(".flac") { pcm.to_flac() } else { pcm.to_wav() };
                Ok((write(&m.file, &data)?, format!("sound/{}", inside(&m.file))))
            })
            .collect::<Result<_, RustyRarError>>()?;

        let mut files = Vec::new();
        let mut donor = None;
        if bo2 {
            // Os sons que já estavam no banco entram de novo nele.
            for ext in ["sabs", "sabl"] {
                let kept: Vec<&Sound> = old.iter().filter(|s| s.streamed == (ext == "sabs")).collect();
                if kept.is_empty() {
                    continue;
                }
                let name = format!("{bank}.{ext}");
                let lost = || RustyRarError::Other(t!("{name} não está ao lado do .ff, e sem ele os sons que você já tinha criado se perderiam.", "{name} is not next to the .ff, and without it the sounds you had already created would be lost."));
                let from = self.beside(&name)?.ok_or_else(lost)?;
                let entries = soundbank::list(&from)?;
                for s in kept {
                    let e = entries.iter().find(|e| e.id == s.id).ok_or_else(lost)?;
                    write(&s.file, &soundbank::read(&from, e)?)?;
                }
            }
            let mut rows: Vec<&Sound> = old.iter().chain(&made).collect();
            // As variações de um som precisam ficar juntas na tabela.
            rows.sort_by_key(|s| s.name.to_lowercase());
            let table: String = std::iter::once(COLUMNS.to_owned()).chain(rows.into_iter().map(row)).map(|r| r + "\n").collect();
            write(&format!("soundbank/{bank}.aliases.csv"), table.as_bytes())?;
        } else {
            let mut all = Vec::new();
            if let Some(i) = at {
                all = Alias::of_bank(&map, &data, i).ok_or_else(|| RustyRarError::Other(t!("O banco {bank} deste .ff não foi criado pelo CODRAR.", "The bank {bank} in this .ff was not created by CODRAR.")))?;
                all.retain(|a| !count.contains_key(&a.name.to_lowercase()));
            }
            for (s, m) in new.iter().zip(&made) {
                all.push(Alias::new(self.game, &m.name, inside(&m.file), &s.play)?);
            }
            let ff = work.path().join("codrar_sons.ff");
            ff::write(self.game, "codrar_sons", &voices(self.game, &bank, &all)?, &ff, &|_| true)?;
            donor = Some(ff);

            let name = format!("{stem}_codrar.iwd");
            let iwd = side.join(&name);
            match self.beside(&name)? {
                Some(p) => fs::copy(p, &iwd).map(|_| ())?,
                None => crate::project::create_blank(&iwd, self.game)?,
            }
            let quiet = ProgressTracker::noop("iwd");
            change_package(&ChangeOptions { archive: iwd, placed, exact: true, game: Some(self.game), ..Default::default() }, &quiet, job.cancel)?;
            files.push(name);
        }
        let pieces: Vec<Piece> = if waw {
            let mut names: Vec<&Sound> = made.iter().collect();
            names.sort_by_key(|s| s.name.to_lowercase());
            names.dedup_by_key(|s| s.name.to_lowercase());
            names.iter().map(|s| Piece { kind: "sound".into(), old: index("sound", &|n| n.eq_ignore_ascii_case(&s.name)), name: s.name.clone() }).collect()
        } else {
            vec![Piece { kind: "soundbank".into(), name: bank.clone(), old: at }]
        };

        let none = HashSet::new();
        let built = self.link(job, zone, &stem, &pieces, &none, &none, work.path(), donor.as_deref().map(|ff| Donor { ff, more: &[], first: true, lines: &[], aside: false }))?;
        job.tracker.set_current_file(tr("Conferindo o pacote novo", "Checking the new package"));
        ff::fix_rebuilt(&self.path, &built)?;
        let fresh = ff::inflate(&built, &|_, _| !job.cancel.is_cancelled())?;
        let new = Map::open(self.game, &fresh)?;
        job.cancel.check()?;
        self.compare(job, zone, &new.zone, &pieces, &[], &none, "", "")?;
        // Todos os sons do CODRAR precisam estar lá, tocando como foi pedido.
        let there: Vec<Sound> = new.sounds();
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        let same = |a: &Sound, b: &Sound| {
            let distance = !a.placed || a.near == b.near && a.far == b.far;
            a.name == b.name && a.file.eq_ignore_ascii_case(&b.file) && (a.streamed, a.placed, a.looping) == (b.streamed, b.placed, b.looping) && distance && near(a.volume[0], b.volume[0]) && near(a.volume[1], b.volume[1])
        };
        if let Some(s) = old.iter().chain(&made).find(|s| !there.iter().any(|t| same(s, t))) {
            return other(t!("O som {} não ficou como deveria no .ff novo. O original não foi mudado.", "The sound {} did not come out right in the new .ff. The original was not changed.", s.name));
        }
        if bo2 {
            for ext in ["sabs", "sabl"] {
                let name = format!("{bank}.{ext}");
                let from = work.path().join("out").join(&name);
                let mut want = old.iter().chain(&made).filter(|s| s.streamed == (ext == "sabs")).peekable();
                if want.peek().is_none() {
                    continue;
                }
                let list = soundbank::list(&from)?;
                if want.any(|s| !list.iter().any(|e| e.id == s.id && e.frames > 0)) {
                    return other(t!("O arquivo {name} não passou na conferência. O original não foi mudado.", "The file {name} did not pass the check. The original was not changed."));
                }
                fs::copy(&from, side.join(&name))?;
                files.push(name);
            }
        }
        job.tracker.set_current_file(tr("Gravando o pacote novo", "Writing the new package"));
        fs::copy(&built, job.out)?;
        report.note(carried(&files));
        if ff::zone_name(&self.path).is_some() {
            report.unsigned();
        }
        Ok(report)
    }
}

/// O arquivo do BO2 em que fica o áudio de um som.
fn bank_file(s: &Sound) -> String {
    format!("{}.{}", s.bank, if s.streamed { "sabs" } else { "sabl" })
}

/// Por que um som não pode passar de 100%.
fn far(name: &str) -> String {
    t!("O áudio deste som não está em {name} ao lado do .ff. Sem ele, o volume só vai até 100%.", "The audio of this sound is not in {name} next to the .ff. Without it, the volume only goes up to 100%.")
}

/// O caminho a partir da pasta `sound`, que o WaW não escreve.
fn inside(file: &str) -> &str {
    file.strip_prefix("sound/").unwrap_or(file)
}

fn carried(files: &[String]) -> String {
    t!(
        "O áudio fica em {}, ao lado do .ff. Leve junto quando copiar o mod.",
        "The audio is in {}, next to the .ff. Take it along when you copy the mod.",
        files.join(tr(" e ", " and "))
    )
}
