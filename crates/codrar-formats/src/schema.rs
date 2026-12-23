//! Descrição das estruturas de cada jogo, gerada por tools/schema.py a partir do OpenAssetTools (GPL-3.0).
use crate::fastfile::Game;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fmt {
    I1,
    U1,
    B1,
    I2,
    U2,
    I4,
    U4,
    I8,
    U8,
    F4,
    F8,
    Void,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    BitOr,
    Xor,
    BitAnd,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Shl,
    Shr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

/// Conta usada em quantidades e condições.
#[derive(Debug)]
pub enum Expr {
    Const(i64),
    /// Campo da estrutura `st` em leitura. Cada item depois do primeiro em `path` segue um ponteiro.
    Var { st: usize, path: Vec<u32>, fmt: Fmt, index: Vec<(Expr, i64)>, bits: Option<(u32, u32)> },
    Op(Op, Box<Expr>, Box<Expr>),
}

#[derive(Debug)]
pub enum Mod {
    Ptr { count: Option<Expr>, by_index: HashMap<usize, Expr>, size: u32, align: u32 },
    Arr { n: u32, dyn_size: Option<Expr>, dyn_count: Option<Expr>, size: u32 },
}

#[derive(Debug, Clone, Copy)]
pub enum Ty {
    Struct(usize),
    Enum(usize, Fmt),
    Base(Fmt),
}

#[derive(Debug)]
pub struct Member {
    pub name: String,
    pub off: u32,
    pub size: u32,
    pub mods: Vec<Mod>,
    pub ty: Ty,
    /// Vetor escondido num apelido de tipo, como `UShortVec[3]`.
    pub inner: Option<u32>,
    pub bits: Option<(u32, u32)>,
    pub string: bool,
    pub script: bool,
    pub reusable: bool,
    pub leaf: bool,
    pub dynamic: bool,
    pub cond: Option<Expr>,
    pub block: Option<usize>,
    pub align: Option<Expr>,
}

#[derive(Debug)]
pub struct Struct {
    pub name: String,
    pub union: bool,
    pub size: u32,
    pub align: u32,
    pub leaf: bool,
    pub asset: bool,
    pub ptr_reusable: bool,
    pub block: Option<usize>,
    pub alloc: Option<Expr>,
    pub dynamic: Option<usize>,
    pub members: Vec<Member>,
    /// Ordem de declaração, usada para mostrar.
    pub show: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Temp,
    Runtime,
    Delay,
    Normal,
}

#[derive(Debug)]
pub struct Kind {
    pub name: String,
    pub st: usize,
    pub title: Vec<String>,
    pub fixed: Option<String>,
}

#[derive(Debug)]
pub struct Schema {
    pub structs: Vec<Struct>,
    pub enums: Vec<HashMap<i64, String>>,
    pub blocks: Vec<BlockKind>,
    pub normal: usize,
    pub kinds: HashMap<u32, Kind>,
}

impl Schema {
    /// Só campos com nome, sempre presentes: cada item cabe numa linha de tabela.
    pub fn simple(&self, st: usize) -> bool {
        let s = &self.structs[st];
        s.leaf && !s.union && s.members.iter().all(|m| !m.name.is_empty() && m.cond.is_none() && m.block.is_none())
    }
}

pub fn of(game: Game) -> &'static Schema {
    static ALL: [OnceLock<Schema>; 3] = [const { OnceLock::new() }; 3];
    let (i, text) = match game {
        Game::WorldAtWar => (0, include_str!("../assets/schema/t4.json")),
        Game::BlackOps => (1, include_str!("../assets/schema/t5.json")),
        Game::BlackOps2 => (2, include_str!("../assets/schema/t6.json")),
    };
    ALL[i].get_or_init(|| parse(&serde_json::from_str(text).expect("esquema embutido")))
}

fn num(v: &Value) -> u32 {
    v.as_i64().unwrap_or(0) as u32
}
fn arr(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

fn fmt(v: &Value) -> Fmt {
    match v.as_str().unwrap_or("v") {
        "i1" => Fmt::I1,
        "u1" => Fmt::U1,
        "b1" => Fmt::B1,
        "i2" => Fmt::I2,
        "u2" => Fmt::U2,
        "i4" => Fmt::I4,
        "u4" => Fmt::U4,
        "i8" => Fmt::I8,
        "u8" => Fmt::U8,
        "f4" => Fmt::F4,
        "f8" => Fmt::F8,
        _ => Fmt::Void,
    }
}

fn pair(v: &Value) -> Option<(u32, u32)> {
    v.as_array().map(|a| (num(&a[0]), num(&a[1])))
}

fn expr(v: &Value) -> Option<Expr> {
    if let Some(n) = v.as_i64() {
        return Some(Expr::Const(n));
    }
    let a = v.as_array()?;
    let op = match a[0].as_str()? {
        "v" => {
            return Some(Expr::Var {
                st: num(&a[1]) as usize,
                path: arr(&a[2]).iter().map(num).collect(),
                fmt: fmt(&a[3]),
                index: arr(&a[4]).iter().filter_map(|i| Some((expr(&i[0])?, i[1].as_i64()?))).collect(),
                bits: a.get(5).and_then(pair),
            });
        }
        "||" => Op::Or,
        "&&" => Op::And,
        "|" => Op::BitOr,
        "^" => Op::Xor,
        "&" => Op::BitAnd,
        "==" => Op::Eq,
        "!=" => Op::Ne,
        "<" => Op::Lt,
        ">" => Op::Gt,
        "<=" => Op::Le,
        ">=" => Op::Ge,
        "<<" => Op::Shl,
        ">>" => Op::Shr,
        "+" => Op::Add,
        "-" => Op::Sub,
        "*" => Op::Mul,
        "/" => Op::Div,
        _ => Op::Rem,
    };
    Some(Expr::Op(op, Box::new(expr(&a[1])?), Box::new(expr(&a[2])?)))
}

fn member(m: &Value) -> Member {
    let t = &m["t"];
    let ty = if let Some(r) = t["r"].as_u64() {
        Ty::Struct(r as usize)
    } else if let Some(e) = t["e"].as_u64() {
        Ty::Enum(e as usize, fmt(&t["f"]))
    } else {
        Ty::Base(fmt(&t["f"]))
    };
    let mods = arr(&m["mods"]).iter().map(|x| {
        let size = num(&x["s"]);
        if let Some(n) = x["n"].as_u64() {
            Mod::Arr { n: n as u32, dyn_size: expr(&x["ds"]), dyn_count: expr(&x["dc"]), size }
        } else {
            let by = x["by"].as_object().into_iter().flatten();
            Mod::Ptr {
                count: expr(&x["p"]),
                by_index: by.filter_map(|(k, v)| Some((k.parse().ok()?, expr(v)?))).collect(),
                size,
                align: num(&x["a"]),
            }
        }
    });
    Member {
        name: text(&m["n"]),
        off: num(&m["o"]),
        size: num(&m["s"]),
        mods: mods.collect(),
        ty,
        inner: t["n"].as_array().map(|n| n.iter().map(num).product()),
        bits: pair(&m["bits"]),
        string: flag(&m["str"]),
        script: flag(&m["scr"]),
        reusable: flag(&m["re"]),
        leaf: flag(&m["leaf"]),
        dynamic: flag(&m["dyn"]),
        cond: expr(&m["c"]),
        block: m["b"].as_u64().map(|b| b as usize),
        align: expr(&m["al"]),
    }
}

fn parse(v: &Value) -> Schema {
    let structs = arr(&v["structs"]).iter().map(|s| Struct {
        name: text(&s["n"]),
        union: flag(&s["u"]),
        size: num(&s["s"]),
        align: num(&s["a"]),
        leaf: flag(&s["leaf"]),
        asset: s["asset"].is_string(),
        ptr_reusable: flag(&s["pr"]),
        block: s["b"].as_u64().map(|b| b as usize),
        alloc: expr(&s["al"]),
        dynamic: s["d"].as_u64().map(|d| d as usize),
        members: arr(&s["m"]).iter().map(member).collect(),
        show: arr(&s["show"]).iter().map(|i| num(i) as usize).collect(),
    });
    let blocks: Vec<BlockKind> = arr(&v["blocks"])
        .iter()
        .map(|b| match b["kind"].as_str().unwrap_or_default() {
            "temp" => BlockKind::Temp,
            "runtime" => BlockKind::Runtime,
            "delay" => BlockKind::Delay,
            _ => BlockKind::Normal,
        })
        .collect();
    let normal = arr(&v["blocks"]).iter().position(|b| b["kind"] == "normal" && flag(&b["default"])).unwrap_or(0);
    let asset = |name: &str| arr(&v["assets"]).iter().find(|a| a["asset"] == name);
    let mut kinds = HashMap::new();
    for k in arr(&v["kinds"]) {
        // O jogo tem dois tipos de mapa de colisão com a mesma estrutura.
        let Some(a) = asset(k["asset"].as_str().unwrap_or_default()).or_else(|| asset("AssetClipMapPvs")) else { continue };
        kinds.insert(
            num(&k["id"]),
            Kind {
                name: text(&k["kind"]),
                st: num(&a["struct"]) as usize,
                title: arr(&a["name"]).iter().map(text).collect(),
                fixed: a["fixed"].as_str().map(str::to_owned),
            },
        );
    }
    Schema {
        structs: structs.collect(),
        enums: arr(&v["enums"])
            .iter()
            .map(|e| e.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_owned()))).collect())
            .collect(),
        blocks,
        normal,
        kinds,
    }
}
