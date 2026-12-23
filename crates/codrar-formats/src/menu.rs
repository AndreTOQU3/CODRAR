//! Reescreve os menus de BO1 e BO2 no formato de texto `.menu`, a partir dos campos lidos da zona.
//! O modelo é o texto que o OpenAssetTools gera para WaW. Campo sem palavra conhecida sai com o
//! próprio nome, para nada se perder.
use crate::fastfile::Game;
use serde_json::{Map, Value};
use std::{fmt::Write, sync::OnceLock};

const NONE: Value = Value::Null;
const OPS: [&str; 24] = [
    "", ")", "*", "/", "%", "+", "-", "-", "!", "<", "<=", ">", ">=", "==", "!=", "&&", "||", "(", ",", "&", "|", "~", "<<", ">>",
];
/// Precedência de cada operador, como em C; funções e valores ficam acima de todos.
const PRECEDENCE: [u8; 24] = [0, 0, 11, 11, 11, 10, 10, 12, 12, 8, 8, 8, 8, 7, 7, 3, 2, 0, 1, 6, 4, 12, 9, 9];
const ATOM: u8 = 13;

#[derive(Clone, Copy)]
struct Function {
    argument: Option<bool>,
    name: Option<&'static str>,
}

/// Função das expressões pelo número usado no arquivo.
fn function(game: Game, index: usize) -> Function {
    static TABLES: OnceLock<[Vec<(usize, Function)>; 2]> = OnceLock::new();
    let tables = TABLES.get_or_init(|| {
        let mut t = [Vec::new(), Vec::new()];
        for line in include_str!("../assets/menu_functions.txt").lines().filter(|l| l.starts_with("BO")) {
            let mut w = line.split(' ');
            let (Some(g), Some(i), Some(a), Some(n)) = (w.next(), w.next(), w.next(), w.next()) else { continue };
            let argument = match a {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            };
            t[usize::from(g == "BO2")].push((i.parse().unwrap_or(0), Function { argument, name: (n != "-").then_some(n) }));
        }
        t
    });
    let t = &tables[usize::from(game == Game::BlackOps2)];
    match t.binary_search_by_key(&index, |f| f.0) {
        Ok(p) => t[p].1,
        Err(_) => Function { argument: None, name: None },
    }
}

fn quoted(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Uma expressão guardada em notação pós-fixa, escrita como no arquivo original.
fn expression(game: Game, e: &Value) -> Option<String> {
    let rpn = e["rpn"].as_array().filter(|r| !r.is_empty())?;
    let mut raw = String::new();
    let mut stack: Vec<(u8, String)> = Vec::new();
    let mut broken = false;
    for r in rpn {
        match r["type"].as_u64() {
            Some(0) => {
                let v = match r["data"]["constant"]["internals"].as_object().and_then(|o| o.values().next()) {
                    Some(Value::String(s)) => quoted(s),
                    Some(v) => v.to_string(),
                    None => "\"\"".into(),
                };
                let _ = write!(raw, " {v}");
                // Número negativo recebe parênteses quando vira operando de algo mais forte.
                stack.push((if v.starts_with('-') { PRECEDENCE[7] } else { ATOM }, v));
            }
            Some(1) => {
                let i = r["data"]["cmdIdx"].as_u64().unwrap_or(0) as usize;
                match i {
                    0 | 1 | 17 => {}
                    7 | 8 | 21 => match stack.pop() {
                        Some((p, v)) => stack.push((PRECEDENCE[i], if p <= PRECEDENCE[i] && p != ATOM && !v.starts_with('!') { format!("{}({v})", OPS[i]) } else { format!("{}{v}", OPS[i]) })),
                        None => broken = true,
                    },
                    2..24 => match (stack.pop(), stack.pop()) {
                        (Some((pb, b)), Some((pa, a))) => {
                            let p = PRECEDENCE[i];
                            let a = if pa < p { format!("({a})") } else { a };
                            let b = if pb < p || pb == p && i != 18 && !(i == 15 || i == 16) { format!("({b})") } else { b };
                            stack.push((p, if i == 18 { format!("{a}, {b}") } else { format!("{a} {} {b}", OPS[i]) }));
                        }
                        _ => broken = true,
                    },
                    _ => {
                        let f = function(game, i);
                        let name = f.name.map_or_else(|| format!("function{i}"), str::to_string);
                        let _ = write!(raw, " {name}");
                        let argument = if f.argument.unwrap_or(!stack.is_empty()) { stack.pop().map(|v| v.1) } else { None };
                        stack.push((ATOM, format!("{name}({})", argument.unwrap_or_default())));
                        continue;
                    }
                }
                let _ = write!(raw, " {}", OPS[i.min(23)]);
            }
            _ => {}
        }
    }
    match (&stack[..], broken) {
        ([(_, only)], false) => Some(only.clone()),
        // Conta de argumentos desconhecida: mostra a sequência como está no arquivo.
        _ => Some(format!("rpn({})", raw.trim())),
    }
}

/// Separa os comandos de um script nos `;` que estão fora de aspas.
fn statements(script: &str) -> Vec<String> {
    let (mut out, mut now, mut quote) = (Vec::new(), String::new(), false);
    for c in script.chars() {
        match c {
            '"' => {
                quote = !quote;
                now.push(c);
            }
            ';' if !quote => out.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    out.push(now);
    out.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn zero(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => true,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.iter().all(zero),
        Value::Object(o) => o.values().all(zero),
        _ => false,
    }
}

/// Lista de números, inclusive a que vem dentro de um `vec4_t`.
fn numbers(v: &Value) -> Option<&Vec<Value>> {
    v.as_array().or_else(|| v.get("v").and_then(Value::as_array))
}

struct Writer {
    game: Game,
    out: String,
    depth: usize,
}

/// Campos de um bloco que ainda não foram escritos.
struct Fields(Map<String, Value>);
impl Fields {
    fn of(v: &Value) -> Self {
        Self(v.as_object().cloned().unwrap_or_default())
    }
    fn take(&mut self, k: &str) -> Value {
        self.0.remove(k).unwrap_or(NONE)
    }
    fn skip(&mut self, keys: &[&str]) {
        keys.iter().for_each(|k| drop(self.0.remove(*k)));
    }
    /// Descarta um campo com o valor que o jogo usa quando o arquivo não diz nada.
    fn default(&mut self, k: &str, default: f64) {
        let is = |v: &Value| v.as_f64() == Some(default);
        if self.0.get(k).is_some_and(|v| is(v) || v.as_array().is_some_and(|a| a.iter().all(is))) {
            self.0.remove(k);
        }
    }
}

impl Writer {
    fn line(&mut self, s: &str) {
        (0..self.depth).for_each(|_| self.out.push_str("    "));
        self.out.push_str(s);
        self.out.push('\n');
    }
    fn open(&mut self, name: &str) {
        self.line(name);
        self.line("{");
        self.depth += 1;
    }
    fn close(&mut self) {
        self.depth -= 1;
        self.line("}");
    }
    fn property(&mut self, key: &str, value: &str) {
        self.line(format!("{key:<24}{}{value}", if key.len() >= 24 { " " } else { "" }).trim_end());
    }

    /// Escreve um campo com qualquer valor; zero e vazio ficam de fora.
    fn field(&mut self, key: &str, v: &Value) {
        if zero(v) {
            return;
        }
        if let Some(n) = numbers(v).filter(|n| n.iter().all(Value::is_number)) {
            let text: Vec<String> = n.iter().map(Value::to_string).collect();
            return self.property(key, &text.join(" "));
        }
        match v {
            Value::String(s) => self.property(key, &quoted(s)),
            Value::Object(o) if o.contains_key("rpn") => self.expression(&format!("exp {key}"), v),
            Value::Object(o) if o.contains_key("horzAlign") => self.rect(key, v),
            Value::Object(o) if o.contains_key("eventScript") => self.events(v),
            Value::Object(_) => {
                self.open(key);
                self.rest(Fields::of(v));
                self.close();
            }
            Value::Array(a) => a.iter().for_each(|x| self.field(key, x)),
            v => self.property(key, &v.to_string()),
        }
    }
    fn rest(&mut self, f: Fields) {
        f.0.iter().for_each(|(k, v)| self.field(k, v));
    }
    fn take(&mut self, f: &mut Fields, pairs: &[(&str, &str)]) {
        for (field, key) in pairs {
            let v = f.take(field);
            self.field(key, &v);
        }
    }
    fn rect(&mut self, key: &str, r: &Value) {
        let n: Vec<String> = ["x", "y", "w", "h", "horzAlign", "vertAlign"].iter().map(|k| r[*k].to_string()).collect();
        self.property(key, &n.join(" "));
    }
    fn expression(&mut self, key: &str, e: &Value) {
        if let Some(t) = expression(self.game, e) {
            self.property(key, &format!("{t};"));
        }
    }
    fn flags(&mut self, f: &mut Fields, known: &[(u64, &str)]) {
        let mut v = f.take("staticFlags").as_i64().unwrap_or(0) as u64 & 0xffff_ffff;
        for (bit, name) in known {
            if v & bit != 0 {
                self.line(name);
                v &= !bit;
            }
        }
        if v != 0 {
            self.property("staticFlags", &format!("{v:#x}"));
        }
    }
    fn bits(&mut self, f: &mut Fields) {
        for (k, default) in [("showBits", 0), ("hideBits", u64::MAX)] {
            let v = f.take(k);
            let v = v.as_u64().or_else(|| v.as_i64().map(|v| v as u64));
            if let Some(v) = v.filter(|v| *v != default && *v != 0) {
                self.property(k, &format!("{v:#x}"));
            }
        }
    }

    /// `evento { … }`, um para cada tratador da lista encadeada.
    fn events(&mut self, mut h: &Value) {
        while h.is_object() {
            self.open(h["name"].as_str().unwrap_or("event"));
            self.script(&h["eventScript"]);
            self.close();
            h = &h["next"];
        }
    }
    fn keys(&mut self, mut h: &Value) {
        while h.is_object() {
            let k = h["key"].as_u64().unwrap_or(0);
            let c = u8::try_from(k).ok().filter(|c| (b'!'..=b'~').contains(c) && *c != b'"');
            self.open(&c.map_or_else(|| format!("execKeyInt {k}"), |c| format!("execKey \"{}\"", c as char)));
            self.script(&h["keyScript"]);
            self.close();
            h = &h["next"];
        }
    }
    /// A corrente de um evento: comandos soltos e blocos if / else if / else, que podem ter outros dentro.
    fn script(&mut self, mut s: &Value) {
        let mut open: Vec<(i64, i64)> = Vec::new();
        while s.is_object() {
            let id = |v: &Value| (v["constructID"].as_i64().unwrap_or(0), v["blockID"].as_i64().unwrap_or(0));
            let mut parents = Vec::new();
            let mut p = &s["prerequisites"];
            while p.is_object() {
                if p["fireOnTrue"].as_bool() == Some(true) {
                    parents.push(id(p));
                }
                p = &p["next"];
            }
            let keep = open.iter().take_while(|b| parents.contains(b)).count();
            while open.len() > keep {
                open.pop();
                self.close();
            }
            let kind = s["type"].as_u64().unwrap_or(0);
            if kind != 0 {
                let condition = expression(self.game, &s["condition"]).unwrap_or_default();
                self.open(&match kind {
                    1 => format!("if ({condition})"),
                    2 => format!("else if ({condition})"),
                    _ => "else".into(),
                });
                open.push(id(s));
            }
            for x in statements(s["action"].as_str().unwrap_or("")) {
                self.line(&format!("{x};"));
            }
            s = &s["next"];
        }
        open.iter().for_each(|_| self.close());
    }
    /// Comandos guardados como texto simples, como `mouseEnter`.
    fn commands(&mut self, key: &str, v: &Value) {
        if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
            self.open(key);
            statements(s).iter().for_each(|x| self.line(&format!("{x};")));
            self.close();
        }
    }

    fn window(&mut self, w: &mut Fields) {
        w.default("borderSize", 1.0);
        w.default("foreColor", 1.0);
        // Estado calculado pelo jogo: tempo do próximo quadro e cor padrão marcada.
        w.skip(&["nextTime"]);
        self.take(w, &[
            ("style", "style"),
            ("border", "border"),
            ("borderSize", "borderSize"),
            ("backColor", "backcolor"),
            ("foreColor", "forecolor"),
            ("borderColor", "bordercolor"),
            ("outlineColor", "outlinecolor"),
            ("background", "background"),
            ("rotation", "rotation"),
            ("ownerDraw", "ownerdraw"),
            ("ownerDrawFlags", "ownerdrawFlag"),
        ]);
    }
    fn visible(&mut self, expression: &Value, window: &mut Fields) {
        let shown = window.take("dynamicFlags")[0].as_i64().unwrap_or(0) & 4 != 0;
        match self::expression(self.game, expression) {
            Some(e) => self.property("visible", &format!("when({e});")),
            None if shown => self.property("visible", "1"),
            None => {}
        }
    }

    fn menu(&mut self, v: &Value) {
        let mut m = Fields::of(v);
        let mut w = Fields::of(&m.take("window"));
        let items = m.take("items");
        self.open("menuDef");
        self.take(&mut w, &[("name", "name"), ("group", "group")]);
        self.take(&mut m, &[("fullScreen", "fullscreen")]);
        let rect = w.take("rect");
        self.rect("rect", &rect);
        if m.0.get("initialRectInfo") == Some(&rect) {
            m.skip(&["initialRectInfo"]);
        }
        self.flags(&mut w, &[
            (0x10_0000, "decoration"),
            (0x100_0000, "popup"),
            (0x200_0000, "outOfBoundsClick"),
            (0x400_0000, "legacySplitScreenScale"),
            (0x1000_0000, "hiddenDuringFlashbang"),
            (0x2000_0000, "hiddenDuringScope"),
            (0x4000_0000, "hiddenDuringUI"),
        ]);
        let visible = m.take("visibleExp");
        self.window(&mut w);
        self.visible(&visible, &mut w);
        self.rest(w);
        for k in ["ui3dWindowId", "cursorItem", "openSlideSpeed", "closeSlideSpeed", "openSlideDirection", "closeSlideDirection", "openFadingTime", "closeFadingTime", "fadeTimeCounter", "slideTimeCounter"] {
            m.default(k, -1.0);
        }
        self.take(&mut m, &[
            ("focusColor", "focuscolor"),
            ("disableColor", "disablecolor"),
            ("soundName", "soundLoop"),
            ("fadeClamp", "fadeClamp"),
            ("fadeCycle", "fadeCycle"),
            ("fadeAmount", "fadeAmount"),
            ("fadeInAmount", "fadeInAmount"),
            ("blurRadius", "blurWorld"),
            ("allowedBinding", "allowedBinding"),
        ]);
        self.bits(&mut m);
        for (k, name) in [("rectXExp", "exp rect X"), ("rectYExp", "exp rect Y")] {
            let e = m.take(k);
            self.expression(name, &e);
        }
        let (events, keys) = (m.take("onEvent"), m.take("onKey"));
        m.skip(&["itemCount"]);
        self.rest(m);
        self.events(&events);
        self.keys(&keys);
        for i in items.as_array().into_iter().flatten().filter(|i| i.is_object()) {
            self.out.push('\n');
            self.item(i);
        }
        self.close();
    }

    fn item(&mut self, v: &Value) {
        let mut i = Fields::of(v);
        let mut w = Fields::of(&i.take("window"));
        self.open("itemDef");
        self.take(&mut w, &[("name", "name"), ("group", "group")]);
        // "rect" é a mesma posição já somada à do menu.
        w.skip(&["rect"]);
        let rect = w.take("rectClient");
        self.rect("rect", &rect);
        let kind = i.take("type");
        let names = [
            "DEFAULT", "TEXT", "IMAGE", "BUTTON", "LISTBOX", "EDITFIELD", "OWNERDRAW", "NUMERICFIELD", "SLIDER", "YESNO", "MULTI", "DVARENUM", "BIND", "VALIDFILEFIELD",
            "UPREDITFIELD", "GAME_MESSAGE_WINDOW", "BIND2", "HIGHLIGHT", "OWNERDRAW_TEXT", "OD_BUTTON", "OD_TEXT_BUTTON", "BUTTON_NO_TEXT", "ALPHANUMERICFIELD",
        ];
        let n = kind.as_u64().unwrap_or(0) as usize;
        if n > 0 {
            self.property("type", &names.get(n).map_or_else(|| n.to_string(), |s| format!("ITEM_TYPE_{s}")));
        }
        if i.0.get("dataType") == Some(&kind) {
            i.skip(&["dataType"]);
        }
        self.flags(&mut w, &[(0x10_0000, "decoration"), (0x20_0000, "horizontalscroll"), (0x80_0000, "autowrapped")]);
        let visible = i.take("visibleExp");
        self.window(&mut w);
        self.visible(&visible, &mut w);
        self.rest(w);
        i.default("ui3dWindowId", -1.0);
        self.take(&mut i, &[("dvar", "dvar"), ("dvarTest", "dvarTest")]);
        let enable = i.take("enableDvar");
        let flags = i.take("dvarFlags").as_u64().unwrap_or(0);
        if let Some(e) = enable.as_str() {
            let key = [(1, "enableDvar"), (2, "disableDvar"), (4, "showDvar"), (8, "hideDvar"), (16, "focusDvar")].iter().find(|k| flags & k.0 != 0).map_or("dvarValues", |k| k.1);
            self.property(key, &format!("{{ {} }}", e.trim()));
        }
        self.bits(&mut i);
        let data = i.take("typeData");
        let rects = i.take("rectExpData");
        for (k, name) in [("rectXExp", "exp rect X"), ("rectYExp", "exp rect Y"), ("rectWExp", "exp rect W"), ("rectHExp", "exp rect H")] {
            self.expression(name, &rects[k]);
        }
        let alpha = i.take("forecolorAExp");
        self.expression("exp forecolor A", &alpha);
        if data["textDef"].is_object() {
            self.text(&data["textDef"]);
        }
        self.expression("exp material", &data["imageDef"]["materialExp"]);
        self.expression("exp ownerdraw", &data["ownerDrawDef"]["dataExp"]);
        self.focus(&data["blankButtonDef"]);
        let (events, animation) = (i.take("onEvent"), i.take("animInfo"));
        self.rest(i);
        self.events(&events);
        for a in animation["animStates"].as_array().into_iter().flatten().filter(|a| a.is_object()) {
            let mut a = Fields::of(a);
            self.open("animState");
            self.take(&mut a, &[("name", "name"), ("rectClient", "rect")]);
            let events = a.take("onEvent");
            self.rest(a);
            self.events(&events);
            self.close();
        }
        self.close();
    }

    fn text(&mut self, v: &Value) {
        let mut t = Fields::of(v);
        if let Some(s) = t.take("text").as_str() {
            self.property("text", &quoted(s));
        }
        let e = t.take("textExpData");
        self.expression("exp text", &e["textExp"]);
        self.take(&mut t, &[
            ("alignment", "align"),
            ("textAlignMode", "textalign"),
            ("textalignx", "textalignx"),
            ("textaligny", "textaligny"),
            ("textscale", "textscale"),
            ("textStyle", "textstyle"),
            ("fontEnum", "textfont"),
        ]);
        let data = t.take("textTypeData");
        self.rest(t);
        self.take(&mut Fields::of(&data["gameMsgDef"]), &[("gameMsgWindowIndex", "gamemsgwindowindex"), ("gameMsgWindowMode", "gamemsgwindowmode")]);
        self.focus(&data["focusItemDef"]);
    }

    fn focus(&mut self, f: &Value) {
        for k in ["mouseEnterText", "mouseExitText", "mouseEnter", "mouseExit"] {
            self.commands(k, &f[k]);
        }
        self.keys(&f["onKey"]);
        let data = &f["focusTypeData"];
        self.take(&mut Fields::of(&data["enumDvar"]), &[("enumDvarName", "dvarEnumList")]);
        let mut e = Fields::of(&data["editField"]);
        for k in ["defVal", "minVal", "maxVal"] {
            e.default(k, -1.0);
        }
        self.rest(e);

        let mut m = Fields::of(&data["multi"]);
        let count = m.take("count").as_u64().unwrap_or(0) as usize;
        let (names, texts, values) = (m.take("dvarList"), m.take("dvarStr"), m.take("dvarValue"));
        let strings = !zero(&m.take("strDef"));
        if count > 0 {
            let pairs: Vec<String> = (0..count)
                .map(|n| format!("{} {}", quoted(names[n].as_str().unwrap_or("")), if strings { quoted(texts[n].as_str().unwrap_or("")) } else { values[n].to_string() }))
                .collect();
            self.property(if strings { "dvarStrList" } else { "dvarFloatList" }, &format!("{{ {} }}", pairs.join(" ")));
        }
        self.rest(m);

        let mut l = Fields::of(&data["listBox"]);
        self.take(&mut l, &[("special", "feeder"), ("elementWidth", "elementwidth"), ("elementHeight", "elementheight")]);
        let columns = l.take("columnInfo");
        let count = l.take("numColumns").as_u64().unwrap_or(0) as usize;
        if count > 0 {
            self.property("columns", &count.to_string());
            for c in columns.as_array().into_iter().flatten().take(count) {
                let r = &c["rect"];
                let n: Vec<String> = [&r["x"], &r["y"], &r["w"], &r["h"], &r["horzAlign"], &r["vertAlign"], &c["maxChars"], &c["elementStyle"]].iter().map(|v| v.to_string()).collect();
                self.property("", &format!("{:<24}{}", "", n.join(" ")));
            }
        }
        self.rest(l);
    }
}

/// Primeiro arquivo-fonte citado nas expressões do menu.
fn source(v: &Value) -> Option<&str> {
    match v {
        Value::Object(o) => o.get("filename").and_then(Value::as_str).filter(|s| !s.is_empty()).or_else(|| o.values().find_map(source)),
        Value::Array(a) => a.iter().find_map(source),
        _ => None,
    }
}

/// Um menu com muitos `else if` passa do limite de profundidade normal do leitor de JSON.
fn parse(json: &str) -> Option<Value> {
    let mut d = serde_json::Deserializer::from_str(json);
    d.disable_recursion_limit();
    serde::Deserialize::deserialize(&mut d).ok()
}

pub(crate) fn menu(game: Game, json: &str) -> Option<String> {
    let v = parse(json)?;
    let mut w = Writer { game, out: String::new(), depth: 0 };
    if let Some(s) = source(&v) {
        w.line(&format!("// {s}"));
    }
    w.line("{");
    w.depth = 1;
    w.menu(&v);
    w.close();
    Some(w.out)
}

pub(crate) fn list(json: &str) -> Option<String> {
    let v = parse(json)?;
    let mut w = Writer { game: Game::BlackOps, out: String::from("{\n"), depth: 1 };
    for m in v["menus"].as_array()? {
        w.line(&format!("loadMenu {{ {} }}", quoted(m.as_str().unwrap_or(""))));
    }
    w.close();
    Some(w.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn constant(v: Value) -> Value {
        json!({"type": 0, "data": {"constant": {"internals": {"v": v}}}})
    }
    fn op(i: u32) -> Value {
        json!({"type": 1, "data": {"cmdIdx": i}})
    }

    #[test]
    fn expressao_volta_a_notacao_comum() {
        // dvarbool("a") && !(1 + 2 * 3 == 4), com tablelookup de vários argumentos.
        let e = json!({"rpn": [constant(json!("a")), op(31), constant(json!(1)), constant(json!(2)), constant(json!(3)), op(2), op(5), constant(json!(4)), op(13), op(8), op(15), {"type": 3}]});
        assert_eq!(expression(Game::BlackOps, &e).unwrap(), "dvarbool(\"a\") && !(1 + 2 * 3 == 4)");
        let e = json!({"rpn": [constant(json!("t.csv")), constant(json!(1)), op(18), constant(json!("x")), op(18), op(61)]});
        assert_eq!(expression(Game::BlackOps2, &e).unwrap(), "tablelookup(\"t.csv\", 1, \"x\")");
        let e = json!({"rpn": [constant(json!(8)), constant(json!(2)), constant(json!(1)), op(6), op(6)]});
        assert_eq!(expression(Game::BlackOps, &e).unwrap(), "8 - (2 - 1)");
        assert_eq!(expression(Game::BlackOps, &json!({"rpn": null})), None);
    }

    #[test]
    fn script_tem_blocos() {
        let one = json!([constant(json!(1))]);
        let s = json!({"type": 0, "action": "play \"a;b\" ; ; close self ;", "next":
            {"type": 1, "constructID": 1, "blockID": 1, "condition": {"rpn": one}, "action": "x ;", "next":
            {"type": 1, "constructID": 2, "blockID": 2, "condition": {"rpn": one}, "action": "y ;", "prerequisites": {"constructID": 1, "blockID": 1, "fireOnTrue": true}, "next":
            {"type": 3, "constructID": 1, "blockID": 3, "action": "z ;", "prerequisites": {"constructID": 1, "blockID": 1, "fireOnTrue": false}}}}});
        let mut w = Writer { game: Game::BlackOps, out: String::new(), depth: 0 };
        w.script(&s);
        assert_eq!(w.out, "play \"a;b\";\nclose self;\nif (1)\n{\n    x;\n    if (1)\n    {\n        y;\n    }\n}\nelse\n{\n    z;\n}\n");
    }
}
