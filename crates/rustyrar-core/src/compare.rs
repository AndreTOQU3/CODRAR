//! Compara dois pacotes: o que só um deles tem e o que mudou.
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use codrar_formats::fastfile as ff;
use codrar_formats::lang::tr;
use codrar_formats::zone::Zone;
use codrar_formats::{ipak, soundbank};
use rayon::prelude::*;

use crate::RustyRarError;
use crate::detect::detect_format;
use crate::model::ArchiveFormat;
use crate::pending;
use crate::progress::{CancelToken, ProgressTracker};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// Só o primeiro pacote tem.
    Left,
    /// Só o segundo pacote tem.
    Right,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub path: String,
    pub change: Change,
}

#[derive(Debug, Clone, Default)]
pub struct Compared {
    pub differences: Vec<Difference>,
    pub same: usize,
}

/// Os itens pelo caminho em minúsculas, com o caminho e o lugar de cada um.
type Index = BTreeMap<String, (String, usize)>;

fn index(archive: &Path, password: Option<&str>) -> Result<Index, RustyRarError> {
    let listing = crate::list_archive(archive, password)?;
    Ok(listing.entries.into_iter().enumerate().filter(|(_, e)| !e.is_dir).map(|(i, e)| (e.path.to_lowercase(), (e.path, i))).collect())
}

pub fn compare_packages(left: (&Path, Option<&str>), right: (&Path, Option<&str>), tracker: &ProgressTracker, cancel: &CancelToken) -> Result<Compared, RustyRarError> {
    let (a, b) = (pending::live(left.0), pending::live(right.0));
    let (fa, fb) = (detect_format(&a)?, detect_format(&b)?);
    let own = |f| matches!(f, ArchiveFormat::FastFile | ArchiveFormat::Ipak | ArchiveFormat::SoundBank);
    if fa != fb && (own(fa) || own(fb)) {
        return Err(RustyRarError::Other(tr("Só dá para comparar dois pacotes do mesmo tipo.", "Only two packages of the same type can be compared.").into()));
    }
    tracker.set_current_file(tr("Lendo os dois pacotes", "Reading both packages"));
    let (ia, ib) = (index(&a, left.1)?, index(&b, right.1)?);
    let both: Vec<(&String, usize, usize)> = ia.iter().filter_map(|(k, x)| Some((&x.0, x.1, ib.get(k)?.1))).collect();
    let total = both.len() as u64;
    let done = std::sync::atomic::AtomicU64::new(0);
    let step = || {
        tracker.fraction(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, total);
        cancel.check()
    };
    tracker.set_current_file(tr("Comparando os itens", "Comparing the items"));
    let equal: Vec<bool> = match fa {
        ArchiveFormat::FastFile => {
            let open = |p: &Path| -> Result<_, RustyRarError> {
                let game = ff::detect(p)?;
                let data = ff::inflate(p, &|_, _| !cancel.is_cancelled())?;
                let zone = Zone::parse(game, &data, &|_, _| !cancel.is_cancelled())?;
                let places = ff::places(game, &data);
                let sounds: BTreeMap<String, u64> = places.iter().map(|p| (p.name.replace('\\', "/"), print(p.data(&data)))).collect();
                Ok((zone, sounds))
            };
            let (x, y) = rayon::join(|| open(&a), || open(&b));
            cancel.check()?;
            let ((za, sa), (zb, sb)) = (x?, y?);
            if za.game != zb.game {
                return Err(RustyRarError::Other(tr("Os dois .ff são de jogos diferentes.", "The two .ff files are from different games.").into()));
            }
            let none = HashSet::new();
            let same = |&(path, i, j): &(&String, usize, usize)| -> Result<bool, RustyRarError> {
                step()?;
                // Depois dos itens da zona vêm os sons embutidos do BO1.
                let (Some(p), Some(q)) = (za.assets.get(i), zb.assets.get(j)) else {
                    let name = |s: &BTreeMap<String, u64>| s.get(path.as_str()).copied();
                    return Ok(name(&sa) == name(&sb));
                };
                if (p.kind, p.reference) != (q.kind, q.reference) {
                    return Ok(false);
                }
                let voice = |s: &BTreeMap<String, u64>, n: &str| s.get(&n.replace('\\', "/")).copied();
                Ok(p.reference || za.same(i, &zb, j, &none) && (p.kind != "loadedsound" || voice(&sa, &p.name) == voice(&sb, &q.name)))
            };
            both.par_iter().map(same).collect::<Result<_, _>>()?
        }
        ArchiveFormat::Ipak => {
            let (x, y) = (ipak::list(&a)?, ipak::list(&b)?);
            both.iter().map(|&(_, i, j)| x[i].data_hash == y[j].data_hash).collect()
        }
        ArchiveFormat::SoundBank => {
            let (x, y) = (soundbank::list(&a)?, soundbank::list(&b)?);
            let same = |&(_, i, j): &(&String, usize, usize)| -> Result<bool, RustyRarError> {
                step()?;
                let shape = |e: &soundbank::Entry| (e.size, e.rate, e.channels, e.format);
                Ok(shape(&x[i]) == shape(&y[j]) && soundbank::read(&a, &x[i])? == soundbank::read(&b, &y[j])?)
            };
            both.par_iter().map(same).collect::<Result<_, _>>()?
        }
        _ => {
            let (x, y) = (crate::list_archive(&a, left.1)?, crate::list_archive(&b, right.1)?);
            let same = |&(_, i, j): &(&String, usize, usize)| -> Result<bool, RustyRarError> {
                step()?;
                let (p, q) = (&x.entries[i], &y.entries[j]);
                if p.size != q.size {
                    return Ok(false);
                }
                // Um ZIP com senha pode guardar zero no lugar da soma.
                if let (Some(m), Some(n)) = (p.crc32.filter(|&c| c != 0), q.crc32.filter(|&c| c != 0)) {
                    return Ok(m == n);
                }
                let read = |path: &Path, e: &str, pw| crate::read_entry(path, e, pw, usize::MAX >> 1).map(|r| r.0);
                Ok(read(&a, &p.path, left.1)? == read(&b, &q.path, right.1)?)
            };
            both.par_iter().map(same).collect::<Result<_, _>>()?
        }
    };
    cancel.check()?;
    let mut out = Compared { same: equal.iter().filter(|e| **e).count(), differences: Vec::new() };
    let mut add = |path: &String, change| out.differences.push(Difference { path: path.clone(), change });
    both.iter().zip(&equal).filter(|x| !x.1).for_each(|(x, _)| add(x.0, Change::Changed));
    ia.iter().filter(|x| !ib.contains_key(x.0)).for_each(|x| add(&x.1.0, Change::Left));
    ib.iter().filter(|x| !ia.contains_key(x.0)).for_each(|x| add(&x.1.0, Change::Right));
    out.differences.sort_by(|x, y| x.path.to_lowercase().cmp(&y.path.to_lowercase()));
    tracker.finish();
    Ok(out)
}

fn print(data: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    h.write(data);
    h.finish()
}

/// Uma linha da comparação de dois textos, com o número dela em cada um.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub text: String,
}

/// As linhas de dois textos lado a lado. Dos trechos iguais ficam só `around` linhas em volta de cada mudança; um
/// `None` marca onde foram cortadas.
pub fn compare_texts(a: &str, b: &str, around: usize) -> Vec<Option<Line>> {
    let diff = similar::TextDiff::configure().timeout(std::time::Duration::from_secs(5)).diff_lines(a, b);
    let mut out = Vec::new();
    for (n, group) in diff.grouped_ops(around).iter().enumerate() {
        if n > 0 {
            out.push(None);
        }
        for op in group {
            out.extend(diff.iter_changes(op).map(|c| {
                Some(Line { left: c.old_index().map(|i| i + 1), right: c.new_index().map(|i| i + 1), text: c.value().trim_end_matches(['\r', '\n']).to_owned() })
            }));
        }
    }
    out
}
