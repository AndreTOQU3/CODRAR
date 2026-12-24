//! Leitura completa de uma zona (.ff descompactado) e conversão de qualquer recurso em texto JSON.
//! A ordem de leitura segue o carregador do OpenAssetTools (GPL-3.0), com ponteiros de 32 bits.
mod locate;
mod voices;

pub use locate::{Map, NewName, Spot, named_script};
pub use voices::{Alias, Play, Sound, Tune, voices};

use crate::fastfile::Game;
use crate::lang::tr;
use crate::schema::{self, BlockKind, Expr, Fmt, Kind, Member, Mod, Op, Schema, Ty};
use crate::t;
use crate::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

const FOLLOW: u32 = u32::MAX;
const INSERT: u32 = u32::MAX - 1;
/// Um endereço junta o bloco (3 bits) e a posição nele (29 bits), como no arquivo.
const OFF_BITS: u32 = 29;
const OFF_MASK: u32 = (1 << OFF_BITS) - 1;
/// O bloco temporário guarda aqui todos os recursos, sem reaproveitar espaço.
const TEMP: usize = 0;

/// Passando disto, o bloco temporário continua num bloco que a zona não usa: os 29 bits não dão conta das imagens de um mod grande.
const TEMP_FULL: usize = 384 << 20;

/// Avisa o andamento em bytes lidos e total. Devolver `false` cancela.
pub type Progress<'a> = &'a (dyn Fn(u64, u64) -> bool + Sync);

pub struct Asset {
    pub kind: &'static str,
    pub name: String,
    /// Só aponta para um recurso de outro FastFile.
    pub reference: bool,
    st: usize,
    addr: u32,
    /// Recursos abertos durante a leitura deste, para saber o que é dele.
    owner: usize,
    /// Quanto ele ocupa no arquivo descompactado, sem contar os recursos que ele usa.
    pub size: u64,
    /// Os recursos que ele usa diretamente.
    pub uses: Vec<usize>,
}

struct Memory {
    schema: &'static Schema,
    blocks: Vec<Vec<u8>>,
    /// Posição de cada texto usado pelos campos do tipo ScriptString.
    strings: Vec<u32>,
    /// Vetores de estruturas com ponteiros: início, passo, quantidade, nome do campo e recurso dono.
    lists: BTreeMap<u32, List>,
}

#[derive(Clone, Copy)]
struct List {
    stride: u32,
    count: u32,
    name: &'static str,
    owner: usize,
}

pub struct Zone {
    pub game: Game,
    mem: Memory,
    by_addr: HashMap<u32, usize>,
    pub assets: Vec<Asset>,
    /// Sobra de cada bloco e do arquivo. Zero em tudo confirma que a leitura foi exata.
    pub leftover: Vec<usize>,
}

type Current = Vec<u32>;
const NONE: u32 = u32::MAX;

impl Memory {
    fn get(&self, addr: u32, len: usize) -> Result<&[u8]> {
        let block = self.blocks.get((addr >> OFF_BITS) as usize).map_or(&[][..], Vec::as_slice);
        slice(block, (addr & OFF_MASK) as usize, len)
    }

    fn u32(&self, addr: u32) -> Result<u32> {
        u32le(self.get(addr, 4)?, 0)
    }

    fn set(&mut self, addr: u32, v: u32) -> Result<()> {
        let at = (addr & OFF_MASK) as usize;
        match self.blocks.get_mut((addr >> OFF_BITS) as usize).and_then(|b| b.get_mut(at..at + 4)) {
            Some(s) => {
                s.copy_from_slice(&v.to_le_bytes());
                Ok(())
            }
            None => bad(tr("Ponteiro fora da zona", "Pointer outside the zone")),
        }
    }

    fn cstr(&self, addr: u32) -> Result<Cow<'_, str>> {
        let block = self.blocks.get((addr >> OFF_BITS) as usize).map_or(&[][..], Vec::as_slice);
        let text = block.get((addr & OFF_MASK) as usize..).unwrap_or_default();
        let text = &text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())];
        Ok(decode(text))
    }

    fn number(&self, addr: u32, fmt: Fmt, bits: Option<(u32, u32)>) -> Result<i64> {
        Ok(match fmt {
            Fmt::Void => 0,
            Fmt::I1 if bits.is_none() => i64::from(self.get(addr, 1)?[0] as i8),
            Fmt::I2 if bits.is_none() => i64::from(u16le(self.get(addr, 2)?, 0)? as i16),
            Fmt::I4 if bits.is_none() => i64::from(self.u32(addr)? as i32),
            Fmt::U1 | Fmt::B1 | Fmt::I1 | Fmt::U2 | Fmt::I2 | Fmt::U4 | Fmt::I4 | Fmt::U8 | Fmt::I8 => {
                let mut v = [0; 8];
                let n = size_of_fmt(fmt);
                // Um campo de bits pode terminar antes do tamanho do tipo.
                let have = (1..=n).rev().find_map(|n| self.get(addr, n).ok()).unwrap_or_default();
                v[..have.len()].copy_from_slice(have);
                let v = u64::from_le_bytes(v);
                match bits {
                    Some((at, len)) => {
                        let v = (v >> at) & ((1u64 << len.min(63)) - 1);
                        let signed = matches!(fmt, Fmt::I1 | Fmt::I2 | Fmt::I4) && len > 1 && v >> (len - 1) == 1;
                        if signed { v as i64 - (1i64 << len) } else { v as i64 }
                    }
                    None => v as i64,
                }
            }
            Fmt::F4 => f32::from_bits(self.u32(addr)?) as i64,
            Fmt::F8 => f64::from_bits(u64le(self.get(addr, 8)?, 0)?) as i64,
        })
    }

    fn eval(&self, e: &Expr, cur: &Current) -> Result<i64> {
        Ok(match e {
            Expr::Const(v) => *v,
            Expr::Var { st, path, fmt, index, bits } => {
                let mut a = cur[*st];
                if a == NONE {
                    return bad(format!("{}: {}", tr("Estrutura fora de contexto", "Structure out of context"), self.schema.structs[*st].name));
                }
                for (k, off) in path.iter().enumerate() {
                    if k > 0 {
                        a = match self.u32(a)? {
                            0 => return Ok(0),
                            v => v - 1,
                        };
                    }
                    a = a.wrapping_add(*off);
                }
                for (i, stride) in index {
                    a = a.wrapping_add((self.eval(i, cur)? * stride) as u32);
                }
                self.number(a, *fmt, *bits)?
            }
            Expr::Op(op, a, b) => {
                let a = self.eval(a, cur)?;
                match op {
                    Op::Or if a != 0 => return Ok(1),
                    Op::And if a == 0 => return Ok(0),
                    _ => {}
                }
                let b = self.eval(b, cur)?;
                match op {
                    Op::Or | Op::And => i64::from(b != 0),
                    Op::BitOr => a | b,
                    Op::Xor => a ^ b,
                    Op::BitAnd => a & b,
                    Op::Eq => i64::from(a == b),
                    Op::Ne => i64::from(a != b),
                    Op::Lt => i64::from(a < b),
                    Op::Gt => i64::from(a > b),
                    Op::Le => i64::from(a <= b),
                    Op::Ge => i64::from(a >= b),
                    Op::Shl => a.wrapping_shl(b as u32),
                    Op::Shr => a.wrapping_shr(b as u32),
                    Op::Add => a.wrapping_add(b),
                    Op::Sub => a.wrapping_sub(b),
                    Op::Mul => a.wrapping_mul(b),
                    Op::Div => a.checked_div(b).unwrap_or(0),
                    Op::Rem => a.checked_rem(b).unwrap_or(0),
                }
            }
        })
    }

    fn holds(&self, m: &Member, cur: &Current) -> Result<bool> {
        m.cond.as_ref().map_or(Ok(true), |c| Ok(self.eval(c, cur)? != 0))
    }

    fn count(&self, e: Option<&Expr>, cur: &Current) -> Result<usize> {
        let n = e.map_or(Ok(1), |e| self.eval(e, cur))?;
        match usize::try_from(n).ok().filter(|&n| n <= OFF_MASK as usize) {
            Some(n) => Ok(n),
            None => bad(t!("Quantidade inválida na zona ({n})", "Invalid count in the zone ({n})")),
        }
    }
}

fn size_of_fmt(f: Fmt) -> usize {
    match f {
        Fmt::Void => 0,
        Fmt::I1 | Fmt::U1 | Fmt::B1 => 1,
        Fmt::I2 | Fmt::U2 => 2,
        Fmt::I4 | Fmt::U4 | Fmt::F4 => 4,
        Fmt::I8 | Fmt::U8 | Fmt::F8 => 8,
    }
}

fn is_array(e: Option<&Expr>) -> bool {
    match e {
        None => false,
        Some(Expr::Const(n)) => *n > 1,
        Some(_) => true,
    }
}

/// Texto dos jogos: UTF-8 quando válido, senão Latin-1.
fn decode(b: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(b) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(b.iter().map(|&c| c as char).collect()),
    }
}

impl Mod {
    fn ptr_count(&self, index: usize) -> Option<&Expr> {
        match self {
            Mod::Ptr { count, by_index, .. } => by_index.get(&index).or(count.as_ref()),
            Mod::Arr { .. } => None,
        }
    }
    fn any_array(&self) -> bool {
        match self {
            Mod::Ptr { count, by_index, .. } => is_array(count.as_ref()) || by_index.values().any(|e| is_array(Some(e))),
            Mod::Arr { .. } => false,
        }
    }
}

/// Um som ou um texto da zona que dá lugar a outro.
pub struct Swap {
    /// Trecho do arquivo da zona com a tabela de busca, se houver, e os dados do som.
    pub from: std::ops::Range<usize>,
    /// Tamanho da tabela, que não existe no som novo. Um texto não tem.
    pub table: usize,
    pub data: Vec<u8>,
}

/// O que é preciso para mudar o tamanho de um som: tudo o que vem depois dele muda de endereço, e cada
/// ponteiro da zona precisa acompanhar.
struct Shift {
    /// Trechos novos, em ordem, com os tamanhos antigos da tabela e dos dados.
    swaps: Vec<(std::ops::Range<usize>, usize, usize)>,
    used: usize,
    /// Posição em cada bloco sem as trocas.
    pos: Vec<usize>,
    /// Endereço antigo a partir do qual vale cada diferença.
    moved: Vec<Vec<(usize, i64)>>,
    /// Trechos lidos de cada bloco: posição na memória e no arquivo.
    reads: Vec<Vec<(usize, usize)>>,
    /// Ponteiros a corrigir no arquivo.
    links: Vec<(usize, u32)>,
    /// Os ponteiros que levam a cada texto, na ordem de leitura, e onde a leitura estava em cada um.
    texts: HashMap<u32, Vec<Use>>,
    uses: usize,
}

/// Um ponteiro para um texto: onde ele está, onde a leitura do arquivo estava, e a ordem dele entre todos.
#[derive(Clone, Copy)]
struct Use {
    slot: u32,
    at: usize,
    order: usize,
}

struct Loader<'a> {
    mem: Memory,
    data: &'a [u8],
    at: usize,
    pos: Vec<usize>,
    stack: Vec<usize>,
    cur: Current,
    /// Estrutura para o tipo de recurso.
    kind_of: HashMap<usize, u32>,
    assets: Vec<Asset>,
    owner: usize,
    owners: usize,
    /// O que cada recurso aberto ocupa, e o endereço dos que ele usa.
    sizes: Vec<u64>,
    uses: Vec<(usize, u32)>,
    /// Aceita blocos maiores do que o cabeçalho diz.
    grow: bool,
    /// O bloco em que o temporário está agora, e os que ele ainda pode ocupar.
    temp: usize,
    spare: Vec<usize>,
    shift: Option<Shift>,
}

impl Loader<'_> {
    fn block(&self) -> usize {
        match self.top() {
            TEMP => self.temp,
            b => b,
        }
    }

    fn top(&self) -> usize {
        *self.stack.last().unwrap_or(&TEMP)
    }

    fn alloc(&mut self, align: u32) -> Result<u32> {
        if self.top() == TEMP && self.pos[self.temp] > TEMP_FULL {
            self.temp = self.spare.pop().unwrap_or(self.temp);
        }
        let b = self.block();
        let align = align.max(1) as usize;
        self.pos[b] = self.pos[b].div_ceil(align) * align;
        if self.pos[b] > OFF_MASK as usize {
            return bad(tr("Zona grande demais", "Zone is too large"));
        }
        if let Some(s) = &mut self.shift {
            s.pos[b] = s.pos[b].div_ceil(align) * align;
            let gap = self.pos[b] as i64 - s.pos[b] as i64;
            if s.moved[b].last().map_or(0, |m| m.1) != gap {
                s.moved[b].push((s.pos[b], gap));
            }
        }
        Ok((b as u32) << OFF_BITS | self.pos[b] as u32)
    }

    /// Um ponteiro que já tem endereço. Durante uma troca, ele passa a ter o endereço novo.
    fn link(&mut self, slot: u32, v: u32) -> Result<u32> {
        let Some(s) = &mut self.shift else { return Ok(v) };
        if v == 0 || v >= INSERT {
            return Ok(v);
        }
        let (b, at) = (((v - 1) >> OFF_BITS) as usize, ((v - 1) & OFF_MASK) as usize);
        let lost = || Error::Invalid(tr("Ponteiro fora da zona", "Pointer outside the zone").into());
        let moved = s.moved.get(b).ok_or_else(lost)?;
        let gap = moved[..moved.partition_point(|m| m.0 <= at)].last().map_or(0, |m| m.1);
        if gap == 0 {
            return Ok(v);
        }
        let new = (i64::from(v) + gap) as u32;
        let (b, at) = ((slot >> OFF_BITS) as usize, (slot & OFF_MASK) as usize);
        let reads = &s.reads[b];
        let read = reads[..reads.partition_point(|r| r.0 <= at)].last().ok_or_else(lost)?;
        s.links.push((read.1 + at - read.0, new));
        self.mem.set(slot, new)?;
        Ok(new)
    }

    fn read(&mut self, addr: u32, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        let b = self.block();
        let at = (addr & OFF_MASK) as usize;
        if (addr >> OFF_BITS) as usize != b || at != self.pos[b] {
            return bad(tr("Leitura fora de ordem na zona", "Out of order read in the zone"));
        }
        let end = at + len;
        if self.top() == TEMP {
            ensure(end <= OFF_MASK as usize + 1, tr("Zona grande demais", "Zone is too large"))?;
            self.mem.blocks[b].resize(end, 0);
        } else if end > self.mem.blocks[b].len() && self.grow {
            self.mem.blocks[b].resize(end, 0);
        } else if end > self.mem.blocks[b].len() {
            return bad(t!("O bloco {b} da zona estourou", "Zone block {b} overflowed"));
        }
        match self.mem.schema.blocks[self.top()] {
            BlockKind::Runtime => {}
            BlockKind::Delay => return bad(tr("Bloco adiado com dados", "Delayed block with data")),
            _ => {
                let src = slice(self.data, self.at, len)?;
                self.mem.blocks[b][at..end].copy_from_slice(src);
                if let Some(s) = &mut self.shift {
                    if let Some((new, table, size)) = s.swaps.get(s.used).filter(|x| self.at >= x.0.start) {
                        ensure(*new == (self.at..self.at + len), tr("O som não está onde deveria na zona", "The sound is not where it should be in the zone"))?;
                        s.used += 1;
                        self.pos[b] = end;
                        self.at += len;
                        s.pos[b] += size;
                        if *table > 0 {
                            // A tabela ficava no bloco em que o resto do item está.
                            let b = self.stack.iter().rev().nth(1).copied().unwrap_or(TEMP);
                            s.pos[b] = s.pos[b].div_ceil(4) * 4 + table;
                        }
                        return Ok(());
                    }
                    let gap = at as i64 - self.at as i64;
                    if s.reads[b].last().is_none_or(|r| r.0 as i64 - r.1 as i64 != gap) {
                        s.reads[b].push((at, self.at));
                    }
                }
                self.at += len;
                self.sizes[self.owner] += len as u64;
            }
        }
        self.pos[b] = end;
        if let Some(s) = &mut self.shift {
            s.pos[b] += len;
        }
        Ok(())
    }

    fn string(&mut self, slot: u32) -> Result<()> {
        let v = self.mem.u32(slot)?;
        if v == FOLLOW {
            let a = self.alloc(1)?;
            let rest = self.data.get(self.at..).unwrap_or_default();
            let Some(n) = rest.iter().position(|&c| c == 0) else {
                return bad(tr("Dados truncados", "Truncated data"));
            };
            self.read(a, n + 1)?;
            self.mem.set(slot, a + 1)?;
        } else {
            self.link(slot, v)?;
        }
        let v = self.mem.u32(slot)?;
        if let Some(s) = self.shift.as_mut().filter(|_| v != 0) {
            s.uses += 1;
            s.texts.entry(v - 1).or_default().push(Use { slot, at: self.at, order: s.uses });
        }
        Ok(())
    }

    fn strings(&mut self, slot: u32, count: usize) -> Result<Vec<u32>> {
        if self.mem.u32(slot)? == 0 {
            return Ok(vec![]);
        }
        let a = self.alloc(4)?;
        self.mem.set(slot, a + 1)?;
        self.read(a, count * 4)?;
        let slots: Vec<u32> = (0..count as u32).map(|i| a + i * 4).collect();
        for &s in &slots {
            self.string(s)?;
        }
        Ok(slots)
    }

    /// Reserva a posição que outros ponteiros vão consultar.
    fn insert(&mut self) -> Result<u32> {
        self.stack.push(self.mem.schema.normal);
        let a = self.alloc(4)?;
        let b = self.block();
        self.pos[b] += 4;
        if self.grow && self.pos[b] > self.mem.blocks[b].len() {
            self.mem.blocks[b].resize(self.pos[b], 0);
        }
        if let Some(s) = &mut self.shift {
            s.pos[b] += 4;
        }
        self.stack.pop();
        Ok(a)
    }

    fn asset_ptr(&mut self, st: usize, slot: u32) -> Result<()> {
        let v = self.mem.u32(slot)?;
        match v {
            0 => {}
            FOLLOW | INSERT => {
                let s = &self.mem.schema.structs[st];
                // A tabela de textos do WaW é o único recurso fora do bloco temporário.
                let block = s.block.unwrap_or_else(|| self.top());
                self.stack.push(block);
                let align = match &s.alloc {
                    Some(e) => self.mem.eval(e, &self.cur)? as u32,
                    None => s.align,
                };
                let a = self.alloc(align)?;
                let hole = if v == INSERT { Some(self.insert()?) } else { None };
                self.owners += 1;
                self.sizes.push(0);
                let outside = std::mem::replace(&mut self.owner, self.owners);
                self.structure(st, a, true)?;
                self.stack.pop();
                self.register(st, a)?;
                self.owner = outside;
                self.uses.push((outside, a));
                self.mem.set(slot, a + 1)?;
                if let Some(h) = hole {
                    self.mem.set(h, a + 1)?;
                }
            }
            _ => {
                let v = self.link(slot, v)?;
                let v = self.mem.u32(v - 1)?;
                self.mem.set(slot, v)?;
                self.uses.extend(v.checked_sub(1).map(|a| (self.owner, a)));
            }
        }
        Ok(())
    }

    fn register(&mut self, st: usize, addr: u32) -> Result<()> {
        let schema = self.mem.schema;
        let Some(kind) = self.kind_of.get(&st).and_then(|k| schema.kinds.get(k)) else { return Ok(()) };
        let name = title(&self.mem, kind, addr)?;
        let reference = name.starts_with(',');
        self.assets.push(Asset { kind: &kind.name, name: name.trim_start_matches(',').to_owned(), reference, st, addr, owner: self.owner, size: 0, uses: vec![] });
        Ok(())
    }

    fn structure(&mut self, st: usize, addr: u32, start: bool) -> Result<()> {
        let schema = self.mem.schema;
        let s = &schema.structs[st];
        let before = std::mem::replace(&mut self.cur[st], addr);
        if start {
            let len = match s.dynamic {
                Some(_) if s.union => 0,
                Some(d) => s.members[d].off,
                None => s.size,
            };
            self.read(addr, len as usize)?;
        }
        let block = if s.asset { Some(schema.normal) } else { s.block };
        self.stack.extend(block);
        for m in &s.members {
            if matches!(m.cond, Some(Expr::Const(0))) {
                continue;
            }
            let after = m.dynamic || (s.union && s.dynamic.is_some());
            if m.leaf && !after {
                continue;
            }
            let holds = self.mem.holds(m, &self.cur)?;
            if holds {
                let inner = m.block.filter(|&b| b != schema.normal);
                self.stack.extend(inner);
                self.modifier(m, addr + m.off, 0, 0, after).map_err(|e| trace(e, &s.name, &m.name))?;
                if inner.is_some() {
                    self.stack.pop();
                }
            }
            if holds && s.union && m.cond.is_some() {
                break;
            }
        }
        if block.is_some() {
            self.stack.pop();
        }
        self.cur[st] = before;
        Ok(())
    }

    fn many(&mut self, m: &'static Member, addr: u32, count: usize, size: u32, start: bool) -> Result<()> {
        if start {
            self.read(addr, count * size as usize)?;
        }
        if let Ty::Struct(st) = m.ty {
            for i in 0..count as u32 {
                self.structure(st, addr + i * size, false)?;
            }
        }
        Ok(())
    }

    fn modifier(&mut self, m: &'static Member, addr: u32, depth: usize, index: usize, after: bool) -> Result<()> {
        let schema = self.mem.schema;
        let deep = matches!(m.ty, Ty::Struct(s) if !schema.structs[s].leaf);
        let Some(modifier) = m.mods.get(depth) else {
            return match m.ty {
                Ty::Struct(st) if deep => self.structure(st, addr, after),
                _ if after => self.read(addr, m.size as usize),
                _ => Ok(()),
            };
        };
        let next = m.mods.get(depth + 1);
        let more = m.mods[depth + 1..].iter().any(|x| matches!(x, Mod::Ptr { .. }));
        match modifier {
            Mod::Arr { dyn_size: Some(n), size, .. } => {
                let n = self.mem.count(Some(n), &self.cur)?;
                self.read(addr, n * *size as usize)?;
                if deep { self.many(m, addr, n, *size, false) } else { Ok(()) }
            }
            Mod::Ptr { size, align, .. } if !more => {
                if m.string {
                    return self.string(addr);
                }
                let v = self.mem.u32(addr)?;
                if v == 0 {
                    return Ok(());
                }
                let expr = modifier.ptr_count(index);
                let single = !is_array(expr);
                if let (true, Ty::Struct(st)) = (single, m.ty) {
                    if schema.structs[st].asset {
                        return self.asset_ptr(st, addr);
                    }
                }
                let kind = schema.blocks[self.top()];
                if m.reusable && kind == BlockKind::Temp && v < INSERT {
                    let v = self.link(addr, v)?;
                    let v = self.mem.u32(v - 1)?;
                    return self.mem.set(addr, v);
                }
                if m.reusable && kind != BlockKind::Temp && v != FOLLOW {
                    return self.link(addr, v).map(|_| ());
                }
                let align = match &m.align {
                    Some(e) => self.mem.eval(e, &self.cur)? as u32,
                    None => *align,
                };
                let a = self.alloc(align)?;
                self.mem.set(addr, a + 1)?;
                if kind == BlockKind::Temp && v == INSERT {
                    let h = self.insert()?;
                    self.mem.set(h, a + 1)?;
                }
                let deep = deep && kind != BlockKind::Runtime;
                if single {
                    match m.ty {
                        Ty::Struct(st) if deep => self.structure(st, a, true),
                        _ => self.read(a, *size as usize),
                    }
                } else {
                    let n = self.mem.count(expr, &self.cur)?;
                    if deep && n > 0 {
                        self.mem.lists.insert(a, List { stride: *size, count: n as u32, name: &m.name, owner: self.owner });
                    }
                    self.read(a, n * *size as usize)?;
                    if deep { self.many(m, a, n, *size, false) } else { Ok(()) }
                }
            }
            // Vetor de ponteiros, embutido ou apontado.
            _ if next.is_some_and(|n| matches!(n, Mod::Ptr { .. }) && !n.any_array())
                && (matches!(modifier, Mod::Arr { .. }) || is_array(modifier.ptr_count(index))) =>
            {
                let (list, count) = match modifier {
                    Mod::Arr { n, dyn_count, .. } => {
                        let n = match dyn_count {
                            Some(e) => self.mem.count(Some(e), &self.cur)?,
                            None => *n as usize,
                        };
                        if after {
                            self.read(addr, n * 4)?;
                        }
                        (addr, n)
                    }
                    Mod::Ptr { align, .. } => {
                        let v = self.mem.u32(addr)?;
                        if v == 0 || (m.reusable && v != FOLLOW) {
                            return self.link(addr, v).map(|_| ());
                        }
                        let align = match &m.align {
                            Some(e) => self.mem.eval(e, &self.cur)? as u32,
                            None => *align,
                        };
                        let a = self.alloc(align)?;
                        self.mem.set(addr, a + 1)?;
                        let n = self.mem.count(modifier.ptr_count(index), &self.cur)?;
                        self.read(a, n * 4)?;
                        (a, n)
                    }
                };
                let size = match next {
                    Some(Mod::Ptr { size, .. }) => *size as usize,
                    _ => 0,
                };
                for i in 0..count as u32 {
                    let slot = list + i * 4;
                    let v = self.mem.u32(slot)?;
                    if m.string {
                        self.string(slot)?;
                        continue;
                    }
                    if v == 0 {
                        continue;
                    }
                    match m.ty {
                        Ty::Struct(st) if schema.structs[st].asset => self.asset_ptr(st, slot)?,
                        Ty::Struct(st) => {
                            if schema.structs[st].ptr_reusable && v != FOLLOW {
                                self.link(slot, v)?;
                                continue;
                            }
                            let a = self.alloc(schema.structs[st].align)?;
                            self.mem.set(slot, a + 1)?;
                            self.structure(st, a, true)?;
                        }
                        _ => {
                            let a = self.alloc(size as u32)?;
                            self.mem.set(slot, a + 1)?;
                            self.read(a, size)?;
                        }
                    }
                }
                Ok(())
            }
            Mod::Arr { n, dyn_count, size, .. } if next.is_none() => {
                let n = match dyn_count {
                    Some(e) => self.mem.count(Some(e), &self.cur)?,
                    None => *n as usize,
                };
                if after {
                    self.read(addr, n * *size as usize)?;
                }
                if deep { self.many(m, addr, n, *size, false) } else { Ok(()) }
            }
            Mod::Arr { n, size, .. } => {
                for i in 0..*n {
                    self.modifier(m, addr + i * size, depth + 1, index * *n as usize + i as usize, after)?;
                }
                Ok(())
            }
            Mod::Ptr { .. } => bad(format!("{}: {}", tr("Ponteiro não reconhecido", "Unknown pointer"), m.name)),
        }
    }
}

/// Acrescenta o caminho do campo ao erro, para achar o problema.
fn trace(e: Error, st: &str, m: &str) -> Error {
    match e {
        Error::Invalid(s) if s.len() < 400 => Error::Invalid(format!("{s} [{st}.{m}]")),
        e => e,
    }
}

fn title(mem: &Memory, kind: &Kind, addr: u32) -> Result<String> {
    if let Some(f) = &kind.fixed {
        return Ok(f.clone());
    }
    let (mut st, mut at) = (kind.st, addr);
    for (i, part) in kind.title.iter().enumerate() {
        let Some(m) = mem.schema.structs[st].members.iter().find(|m| m.name == *part) else { break };
        at += m.off;
        if i + 1 == kind.title.len() {
            let p = mem.u32(at)?;
            return if p == 0 { Ok(String::new()) } else { Ok(mem.cstr(p - 1)?.into_owned()) };
        }
        if let Ty::Struct(s) = m.ty {
            st = s;
        }
    }
    Ok(String::new())
}

impl Zone {
    pub fn open(path: &Path, progress: Progress) -> Result<Self> {
        let game = fastfile::detect(path)?;
        let data = fastfile::inflate(path, &|n, total| progress(n / 2, total))?;
        Self::parse(game, &data, &|n, total| progress(total / 2 + n / 2, total))
    }

    pub fn parse(game: Game, data: &[u8], progress: Progress) -> Result<Self> {
        Self::start(game, data, false, None, progress).map(|x| x.0)
    }

    /// Troca sons dentro da zona descompactada, mesmo por outros de tamanho diferente. `fields` são números a
    /// mudar em posições fora dos trechos trocados.
    pub fn exchange(game: Game, data: &[u8], mut swaps: Vec<Swap>, fields: &[(usize, u32)]) -> Result<Vec<u8>> {
        swaps.sort_by_key(|s| s.from.start);
        let mut base = data.to_vec();
        for (at, v) in fields {
            let Some(place) = base.get_mut(*at..at + 4) else { return bad(tr("Dados truncados", "Truncated data")) };
            place.copy_from_slice(&v.to_le_bytes());
        }
        let (mut out, mut at, mut places) = (Vec::with_capacity(data.len() + swaps.iter().map(|s| s.data.len()).sum::<usize>()), 0, Vec::new());
        for s in &swaps {
            // Um trecho vazio é um texto que entra onde só havia um ponteiro.
            let size = s.table < s.from.len() || s.table == 0 && s.from.is_empty();
            ensure(at <= s.from.start && size && !s.data.is_empty(), tr("O som não está onde deveria na zona", "The sound is not where it should be in the zone"))?;
            out.extend(slice(&base, at, s.from.start - at)?);
            places.push((out.len()..out.len() + s.data.len(), s.table, s.from.len() - s.table));
            out.extend(&s.data);
            at = s.from.end;
        }
        out.extend(slice(&base, at, base.len() - at)?);
        drop(base);
        let n = schema::of(game).blocks.len();
        let shift = Shift { swaps: places, used: 0, pos: vec![0; n], moved: vec![vec![]; n], reads: vec![vec![]; n], links: vec![], texts: HashMap::new(), uses: 0 };
        let (_, shift, pos) = Self::start(game, &out, true, Some(shift), &|_, _| true)?;
        let Some(s) = shift.filter(|s| s.used == s.swaps.len()) else { return bad(tr("O som não está onde deveria na zona", "The sound is not where it should be in the zone")) };
        for (at, v) in s.links {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let grown = |v: u32, new: usize, old: usize| (i64::from(v) + new as i64 - old as i64) as u32;
        let size = grown(u32le(data, 0)?, out.len(), data.len());
        out[..4].copy_from_slice(&size.to_le_bytes());
        for b in 1..n {
            let at = 8 + b * 4;
            let size = grown(u32le(data, at)?, pos[b], s.pos[b]);
            out[at..at + 4].copy_from_slice(&size.to_le_bytes());
        }
        Ok(out)
    }

    /// Corrige no cabeçalho os blocos menores do que o conteúdo pede. O Linker erra a conta em mapas
    /// do WaW. Devolve se algo mudou.
    pub fn fix_blocks(game: Game, data: &mut [u8]) -> Result<bool> {
        let (zone, ..) = Self::start(game, data, true, None, &|_, _| true)?;
        let mut changed = false;
        for (b, used) in zone.mem.blocks.iter().map(Vec::len).enumerate().skip(1) {
            let at = 8 + b * 4;
            if used > u32le(data, at)? as usize {
                data[at..at + 4].copy_from_slice(&(used as u32).to_le_bytes());
                changed = true;
            }
        }
        Ok(changed)
    }

    fn start(game: Game, data: &[u8], grow: bool, shift: Option<Shift>, progress: Progress) -> Result<(Self, Option<Shift>, Vec<usize>)> {
        // Árvores longas dentro dos mapas pedem mais pilha do que o normal.
        std::thread::scope(|s| {
            let run = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, || Self::walk(game, data, grow, shift, progress))?;
            run.join().unwrap_or_else(|_| bad(tr("Falha ao ler a zona", "Failed to read the zone")))
        })
    }

    fn walk(game: Game, data: &[u8], grow: bool, shift: Option<Shift>, progress: Progress) -> Result<(Self, Option<Shift>, Vec<usize>)> {
        let schema = schema::of(game);
        let n = schema.blocks.len();
        let mut blocks = Vec::new();
        let mut total = 0u64;
        for b in 0..n {
            let size = u32le(data, 8 + b * 4)?;
            total += u64::from(size);
            ensure(size <= OFF_MASK && total <= 4 * MAX_ENTRY, tr("Zona grande demais", "Zone is too large"))?;
            blocks.push(if b == TEMP { Vec::new() } else { vec![0; size as usize] });
        }
        let mut kind_of = HashMap::new();
        for (&id, k) in &schema.kinds {
            // Os dois mapas de colisão usam a mesma estrutura: fica o nome sem "_unused".
            let e = kind_of.entry(k.st).or_insert(id);
            *e = (*e).max(id);
        }
        // Quem mede os blocos (`grow`) ou troca um trecho (`shift`) precisa de cada um no lugar dele.
        let spare = if grow || shift.is_some() { vec![] } else { (1..n).filter(|&b| blocks[b].is_empty()).collect() };
        let mut l = Loader {
            mem: Memory { schema, blocks, strings: vec![], lists: BTreeMap::new() },
            data,
            at: 8 + n * 4,
            pos: vec![0; n],
            stack: vec![schema.normal],
            cur: vec![NONE; schema.structs.len()],
            kind_of,
            assets: vec![],
            owner: 0,
            owners: 0,
            sizes: vec![0],
            uses: vec![],
            grow,
            temp: TEMP,
            spare,
            shift,
        };
        // A lista principal fica num canto do bloco temporário.
        let len = if game == Game::BlackOps2 { 24 } else { 16 };
        l.stack.push(TEMP);
        let list = l.alloc(4)?;
        l.read(list, len)?;
        l.stack.pop();
        let count = l.mem.u32(list)? as usize;
        l.mem.strings = l.strings(list + 4, count)?;
        let mut tail = list + 8;
        if game == Game::BlackOps2 {
            let depends = l.mem.u32(tail)? as usize;
            l.strings(tail + 4, depends)?;
            tail += 8;
        }
        let count = l.mem.u32(tail)?;
        if l.mem.u32(tail + 4)? != 0 {
            let a = l.alloc(4)?;
            l.read(a, count as usize * 8)?;
            for i in 0..count {
                let kind = l.mem.u32(a + i * 8)?;
                if let Some(k) = schema.kinds.get(&kind) {
                    l.asset_ptr(k.st, a + i * 8 + 4).map_err(|e| trace(e, &k.name, &i.to_string()))?;
                }
                if i % 16 == 0 && !progress(l.at as u64, data.len() as u64) {
                    return bad(tr("Operação cancelada", "Operation cancelled"));
                }
            }
        }
        let left = data.len() - l.at;
        ensure(left < 0x10000, tr("Sobraram dados na zona", "Unread data left in the zone"))?;
        let by_addr: HashMap<u32, usize> = l.assets.iter().enumerate().map(|(i, a)| (a.addr, i)).collect();
        let by_owner: HashMap<usize, usize> = l.assets.iter().enumerate().map(|(i, a)| (a.owner, i)).collect();
        l.assets.iter_mut().for_each(|a| a.size = l.sizes[a.owner]);
        for (owner, addr) in l.uses {
            if let (Some(&i), Some(&used)) = (by_owner.get(&owner), by_addr.get(&addr)) {
                if i != used && !l.assets[i].uses.contains(&used) {
                    l.assets[i].uses.push(used);
                }
            }
        }
        let mut leftover: Vec<usize> = (1..n).map(|b| l.mem.blocks[b].len() - l.pos[b]).collect();
        leftover.push(left);
        Ok((Self { game, mem: l.mem, by_addr, assets: l.assets, leftover }, l.shift, l.pos))
    }

    /// Recurso em texto e a extensão certa para ele: menus de BO1 e BO2 em `.menu`, o resto em JSON.
    pub fn text(&self, i: usize) -> (&'static str, String) {
        let json = self.json(i);
        let menu = match (self.game, self.assets[i].kind) {
            (Game::WorldAtWar, _) => None,
            (game, "menu") => crate::menu::menu(game, &json),
            (_, "menulist") => crate::menu::list(&json),
            _ => None,
        };
        match menu {
            Some(m) => (self.extension(i), m),
            None => ("json", json),
        }
    }

    /// Extensão que `text` usa, sem precisar gerar o texto.
    pub fn extension(&self, i: usize) -> &'static str {
        match self.assets[i].kind {
            "menu" | "menulist" if self.game != Game::WorldAtWar => "menu",
            _ => "json",
        }
    }

    /// Memória ocupada pelo conteúdo, em bytes.
    pub fn size(&self) -> usize {
        self.mem.blocks.iter().map(Vec::len).sum()
    }

    /// Se dois recursos têm o mesmo conteúdo, tirando o que muda sem efeito quando a zona é remontada e os sons
    /// com os nomes em `sounds`, que foram trocados.
    pub fn same(&self, i: usize, other: &Self, j: usize, sounds: &HashSet<&str>) -> bool {
        let (a, b) = (self.json(i), other.json(j));
        if a == b {
            return true;
        }
        let kind = self.assets[i].kind;
        let read = |s: &str| {
            let mut d = serde_json::Deserializer::from_str(s);
            d.disable_recursion_limit();
            <serde_json::Value as serde::Deserialize>::deserialize(&mut d).ok()
        };
        let (Some(mut a), Some(mut b)) = (read(&a), read(&b)) else { return false };
        for v in [&mut a, &mut b] {
            match kind {
                // Estatística de memória de vídeo, que o jogo não usa para carregar.
                "image" => {
                    v.as_object_mut().map(|o| o.remove("cardMemory"));
                }
                "soundbank" => without_sounds(v, sounds),
                // Os mesmos pares, em outra ordem.
                "keyvaluepairs" => {
                    // A tabela leva o nome do FF, e o código dele em cada par.
                    if self.assets[i].name != other.assets[j].name {
                        v.as_object_mut().map(|o| o.remove("name"));
                        for p in v["keyValuePairs"].as_array_mut().into_iter().flatten() {
                            p.as_object_mut().map(|o| o.remove("namespaceHash"));
                        }
                    }
                    sort(v);
                }
                // Partições sem bordas e blocos sem lados guardam um ponteiro que ninguém lê.
                k if k.starts_with("clipmap") => drop_unused(v),
                _ => {}
            }
        }
        a == b
    }

    /// Imagem cujos pixels estão na própria zona, em DDS.
    pub fn dds(&self, i: usize) -> Option<Vec<u8>> {
        let v: serde_json::Value = serde_json::from_str(&self.json(i)).ok()?;
        let load = &v["texture"]["loadDef"];
        let number = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let data = match &load["data"] {
            serde_json::Value::Array(a) => a.iter().map(|n| n.as_i64().map(|n| n as u8)).collect::<Option<Vec<u8>>>()?,
            // Pixels que são todos zero, ou que por acaso são letras, saem como um texto.
            serde_json::Value::String(s) if s.is_ascii() => {
                let mut all = s.clone().into_bytes();
                all.resize(number(&load["resourceSize"])?.max(all.len() as u32) as usize, 0);
                all
            }
            d => from_base64(d["base64"].as_str()?),
        };
        let format = number(&load["format"])?;
        let (w, h) = (number(&v["width"])?, number(&v["height"])?);
        let file = image::to_dds(format, self.game == Game::BlackOps2, (w, h), number(&v["mapType"]) == Some(5), &data)?;
        // Só vale se os pixels estiverem todos ali.
        image::decode(&file).is_ok().then_some(file)
    }

    /// Recurso inteiro como JSON, com nomes de campos, enumerações e referências.
    pub fn json(&self, i: usize) -> String {
        let a = &self.assets[i];
        let mut w = Writer { zone: self, owner: a.owner, cur: vec![NONE; self.mem.schema.structs.len()], out: String::new(), indent: 0, path: vec![] };
        w.structure(a.st, a.addr, false);
        w.out.push('\n');
        w.out
    }
}

/// Tira o conteúdo dos sons com esses nomes.
fn without_sounds(v: &mut serde_json::Value, names: &HashSet<&str>) {
    match v {
        serde_json::Value::Array(a) => a.iter_mut().for_each(|x| without_sounds(x, names)),
        serde_json::Value::Object(o) => {
            if o.get("name").and_then(|n| n.as_str()).is_some_and(|n| names.contains(n.replace('\\', "/").as_str())) {
                o.remove("sound");
            }
            o.values_mut().for_each(|x| without_sounds(x, names));
        }
        _ => {}
    }
}

fn sort(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Array(a) => {
            a.iter_mut().for_each(sort);
            a.sort_by_cached_key(ToString::to_string);
        }
        serde_json::Value::Object(o) => o.values_mut().for_each(sort),
        _ => {}
    }
}

fn drop_unused(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Array(a) => a.iter_mut().for_each(drop_unused),
        serde_json::Value::Object(o) => {
            if o.get("borderCount").is_some_and(|n| n == 0) {
                o.remove("borders");
            }
            let none = |n: &serde_json::Value| n.as_array().is_some_and(|a| a.iter().all(|x| x == ""));
            if o.get("numsides").is_some_and(|n| n == 0) && o.get("edgeCount").is_some_and(none) {
                o.remove("baseAdjacentSide");
            }
            o.values_mut().for_each(drop_unused);
        }
        _ => {}
    }
}

struct Writer<'a> {
    zone: &'a Zone,
    cur: Current,
    out: String,
    indent: usize,
    owner: usize,
    /// Ponteiros abertos, para não entrar em ciclos.
    path: Vec<u32>,
}

impl Writer<'_> {
    fn line(&mut self) {
        self.out.push('\n');
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
    }

    fn text(&mut self, s: &str) {
        quote(&mut self.out, s);
    }

    /// Campos de uma estrutura; as sem nome entram na de fora.
    fn fields(&mut self, st: usize, addr: u32, tight: bool, first: &mut bool) {
        let schema = self.zone.mem.schema;
        let s = &schema.structs[st];
        let before = std::mem::replace(&mut self.cur[st], addr);
        let picked: Vec<&Member> = if s.union {
            let ok = |m: &&Member| !matches!(m.cond, Some(Expr::Const(0))) && self.zone.mem.holds(m, &self.cur).unwrap_or(false);
            let by_cond = s.members.iter().filter(|m| m.cond.is_some()).find(ok);
            by_cond.or_else(|| s.show.iter().map(|&i| &s.members[i]).filter(|m| m.cond.is_none()).find(ok)).into_iter().collect()
        } else {
            s.show.iter().map(|&i| &s.members[i]).collect()
        };
        for m in picked {
            let runtime = m.block.is_some_and(|b| matches!(schema.blocks[b], BlockKind::Runtime | BlockKind::Delay));
            if runtime || !self.zone.mem.holds(m, &self.cur).unwrap_or(false) {
                continue;
            }
            if let (true, Ty::Struct(inner), true) = (m.name.is_empty(), m.ty, m.mods.is_empty()) {
                self.fields(inner, addr + m.off, tight, first);
                continue;
            }
            if let Some(Mod::Ptr { count: Some(Expr::Const(0)), .. }) = m.mods.first() {
                continue;
            }
            if !std::mem::take(first) {
                self.out.push(',');
                if tight {
                    self.out.push(' ');
                }
            }
            if !tight {
                self.line();
            }
            self.text(&m.name);
            self.out.push_str(": ");
            if s.name == "snd_asset" && m.name == "data" {
                // O som sai como arquivo de áudio; aqui fica só o tamanho.
                let _ = write!(self.out, "{{\"bytes\": {}}}", self.zone.mem.count(m.mods[0].ptr_count(0), &self.cur).unwrap_or(0));
                continue;
            }
            self.value(m, addr + m.off, 0, 0, tight);
        }
        self.cur[st] = before;
    }

    fn structure(&mut self, st: usize, addr: u32, tight: bool) {
        self.out.push('{');
        self.indent += 1;
        let mut first = true;
        self.fields(st, addr, tight, &mut first);
        self.indent -= 1;
        if !tight && !first {
            self.line();
        }
        self.out.push('}');
    }

    fn value(&mut self, m: &Member, addr: u32, depth: usize, index: usize, tight: bool) {
        let mem = &self.zone.mem;
        let Some(modifier) = m.mods.get(depth) else {
            return self.plain(m, addr, tight);
        };
        match modifier {
            Mod::Arr { n, dyn_size, dyn_count, size } => {
                let n = match dyn_size.as_ref().or(dyn_count.as_ref()) {
                    Some(e) => mem.count(Some(e), &self.cur).unwrap_or(0),
                    None => *n as usize,
                };
                self.list(m, addr, n, *size, depth + 1, index, tight);
            }
            Mod::Ptr { size, .. } => {
                let more = m.mods[depth + 1..].iter().any(|x| matches!(x, Mod::Ptr { .. }));
                let a = match mem.u32(addr) {
                    Ok(v) if v != 0 => v - 1,
                    _ => return self.out.push_str("null"),
                };
                if m.string && !more {
                    let s = mem.cstr(a).unwrap_or_default();
                    return quote(&mut self.out, &s);
                }
                let e = modifier.ptr_count(index);
                if !is_array(e) {
                    if let (Ty::Struct(st), false) = (m.ty, more) {
                        if mem.schema.structs[st].asset {
                            return match self.zone.by_addr.get(&a) {
                                Some(&i) => self.text(&self.zone.assets[i].name),
                                None => self.out.push_str("null"),
                            };
                        }
                    }
                    if let (true, Some((from, list))) = (m.reusable, mem.lists.range(..=a).next_back()) {
                        // Aponta para dentro de uma lista deste recurso: basta dizer qual item.
                        let i = (a - from) / list.stride;
                        if list.owner == self.owner && i < list.count {
                            let s = format!("@{}[{i}]", list.name);
                            return self.text(&s);
                        }
                    }
                    if self.path.contains(&a) || self.path.len() > 200 {
                        return self.out.push_str("null");
                    }
                    self.path.push(a);
                    self.value(m, a, depth + 1, index, tight);
                    self.path.pop();
                    return;
                }
                let n = mem.count(e, &self.cur).unwrap_or(0);
                if self.path.contains(&a) {
                    return self.out.push_str("null");
                }
                self.path.push(a);
                self.list(m, a, n, *size, depth + 1, index, tight);
                self.path.pop();
            }
        }
    }

    fn list(&mut self, m: &Member, addr: u32, n: usize, size: u32, depth: usize, index: usize, tight: bool) {
        let mem = &self.zone.mem;
        let last = m.mods.len() == depth;
        if let (true, Ty::Base(Fmt::I1 | Fmt::U1), None, false) = (last, m.ty, m.inner, m.script) {
            if let Ok(b) = mem.get(addr, n) {
                let end = b.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
                let printable = b[..end].iter().all(|&c| c >= 32 && c != 127 || matches!(c, b'\n' | b'\r' | b'\t'));
                if printable && (end > 0 && n > 4 || matches!(m.ty, Ty::Base(Fmt::I1)) && n > 1) {
                    return quote(&mut self.out, &decode(&b[..end]));
                }
                if n > 256 {
                    self.out.push_str("{\"base64\": \"");
                    base64(&mut self.out, b);
                    self.out.push_str("\"}");
                    return;
                }
            }
        }
        if n == 0 {
            return self.out.push_str("[]");
        }
        let small = match (last, m.ty) {
            (true, Ty::Struct(_)) => false,
            (true, _) => m.inner.is_none(),
            _ => false,
        };
        if let (true, Ty::Struct(st), None, true) = (last, m.ty, m.inner, n > 256) {
            if mem.schema.simple(st) {
                return self.table(st, addr, n, size);
            }
        }
        let row = matches!(m.ty, Ty::Struct(st) if last && mem.schema.structs[st].leaf && mem.schema.structs[st].size <= 80);
        self.out.push('[');
        self.indent += 1;
        for i in 0..n as u32 {
            if i > 0 {
                self.out.push(',');
            }
            if tight || (small && (n <= 32 || i % 32 != 0)) {
                if i > 0 {
                    self.out.push(' ');
                }
            } else {
                self.line();
            }
            self.value(m, addr + i * size, depth, index * n + i as usize, tight || row);
        }
        self.indent -= 1;
        if !tight && !(small && n <= 32) {
            self.line();
        }
        self.out.push(']');
    }

    /// Listas grandes viram uma tabela: os nomes dos campos uma vez só e uma linha por item.
    fn table(&mut self, st: usize, addr: u32, n: usize, size: u32) {
        let s = &self.zone.mem.schema.structs[st];
        self.out.push_str("{\"fields\": [");
        for (k, &i) in s.show.iter().enumerate() {
            if k > 0 {
                self.out.push_str(", ");
            }
            self.text(&s.members[i].name);
        }
        self.out.push_str("], \"rows\": [");
        self.indent += 1;
        for r in 0..n as u32 {
            if r > 0 {
                self.out.push(',');
            }
            self.line();
            self.out.push('[');
            for (k, &i) in s.show.iter().enumerate() {
                if k > 0 {
                    self.out.push_str(", ");
                }
                let m = &s.members[i];
                self.value(m, addr + r * size + m.off, 0, 0, true);
            }
            self.out.push(']');
        }
        self.indent -= 1;
        self.line();
        self.out.push_str("]}");
    }

    fn plain(&mut self, m: &Member, addr: u32, tight: bool) {
        let mem = &self.zone.mem;
        if let Some(n) = m.inner {
            let step = m.size_of_item();
            self.out.push('[');
            for i in 0..n {
                if i > 0 {
                    self.out.push_str(", ");
                }
                self.scalar(m, addr + i * step);
            }
            self.out.push(']');
            return;
        }
        match m.ty {
            Ty::Struct(st) => {
                let s = &mem.schema.structs[st];
                self.structure(st, addr, tight || (s.leaf && s.size <= 32));
            }
            _ => self.scalar(m, addr),
        }
    }

    fn scalar(&mut self, m: &Member, addr: u32) {
        let mem = &self.zone.mem;
        let (names, fmt) = match m.ty {
            Ty::Enum(e, f) => (Some(e), f),
            Ty::Base(f) => (None, f),
            Ty::Struct(st) => return self.structure(st, addr, true),
        };
        let Ok(v) = mem.number(addr, fmt, m.bits) else { return self.out.push_str("null") };
        if m.script {
            let s = mem.strings.get(v as usize).and_then(|&s| mem.u32(s).ok()).filter(|&p| p != 0);
            let s = s.and_then(|p| mem.cstr(p - 1).ok()).unwrap_or_default();
            return quote(&mut self.out, &s);
        }
        if let Some(name) = names.and_then(|e| mem.schema.enums[e].get(&v)) {
            return quote(&mut self.out, name);
        }
        let _ = match fmt {
            Fmt::B1 => write!(self.out, "{}", v != 0),
            Fmt::Void => write!(self.out, "null"),
            Fmt::U8 => write!(self.out, "{}", v as u64),
            Fmt::F4 => {
                let f = f32::from_bits(mem.u32(addr).unwrap_or(0));
                if !f.is_finite() {
                    write!(self.out, "\"{f}\"")
                } else if f != 0.0 && (f.abs() < 1e-5 || f.abs() >= 1e16) {
                    write!(self.out, "{f:e}")
                } else {
                    write!(self.out, "{f}")
                }
            }
            Fmt::F8 => {
                let f = mem.get(addr, 8).ok().and_then(|b| u64le(b, 0).ok()).map_or(0.0, f64::from_bits);
                if f.is_finite() { write!(self.out, "{f}") } else { write!(self.out, "\"{f}\"") }
            }
            _ => write!(self.out, "{v}"),
        };
    }
}

impl Member {
    fn size_of_item(&self) -> u32 {
        match self.ty {
            Ty::Base(f) | Ty::Enum(_, f) => size_of_fmt(f) as u32,
            Ty::Struct(_) => self.size / self.inner.unwrap_or(1).max(1),
        }
    }
}

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn from_base64(s: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => u32::from(c - b'A'),
        b'a'..=b'z' => u32::from(c - b'a') + 26,
        b'0'..=b'9' => u32::from(c - b'0') + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for four in s.trim_end_matches('=').as_bytes().chunks(4) {
        let n = four.iter().enumerate().fold(0, |n, (i, &c)| n | value(c) << (18 - 6 * i));
        out.extend_from_slice(&n.to_be_bytes()[1..four.len()]);
    }
    out
}

fn base64(out: &mut String, b: &[u8]) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for c in b.chunks(3) {
        let v = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(v >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_vai_e_volta() {
        for n in 0..70u8 {
            let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37) ^ 0xa5).collect();
            let mut text = String::new();
            super::base64(&mut text, &data);
            assert_eq!(super::from_base64(&text), data);
        }
    }
}
