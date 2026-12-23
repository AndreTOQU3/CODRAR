//! Compila e descompila scripts do BO2 com o GSC Tool, de xensik. Em WaW e BO1 os scripts já vêm em texto.
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use codrar_formats::t;

use crate::RustyRarError;
use crate::progress::CancelToken;
use crate::tools::{self, TempDir};

const TOOL: [(&str, &[u8]); 1] = [("gsc-tool.exe.zst", include_bytes!("../assets/gsc/gsc-tool.exe.zst"))];

/// Onde o cabeçalho de um script compilado diz em que posição está o nome dele.
const NAME_AT: usize = 0x30;

/// Fica expandido enquanto o programa está aberto.
static UNPACKED: Mutex<Option<TempDir>> = Mutex::new(None);

pub fn close() {
    UNPACKED.lock().unwrap_or_else(|e| e.into_inner()).take();
}

/// Cabeçalho dos scripts compilados do BO2.
pub fn is_compiled(b: &[u8]) -> bool {
    b.starts_with(b"\x80GSC\r\n\0\x06")
}

/// O caminho no jogo, que fica gravado no script compilado.
pub fn name(data: &[u8]) -> Option<String> {
    let at = usize::from(u16::from_le_bytes(data.get(NAME_AT..NAME_AT + 2)?.try_into().ok()?));
    let text = data.get(at..)?.split(|&b| b == 0).next()?;
    std::str::from_utf8(text).ok().filter(|t| is_compiled(data) && !t.is_empty()).map(str::to_owned)
}

/// Tira as duas linhas que o GSC Tool põe antes do código, e a linha vazia depois delas.
/// Alguns mods guardam no pacote o próprio texto descompilado, com essas linhas.
pub fn without_header(data: &[u8]) -> &[u8] {
    let mut text = data;
    while let Some(end) = text.iter().position(|&b| b == b'\n') {
        let line = String::from_utf8_lossy(&text[..end]);
        let line = line.trim();
        if !line.starts_with("//") || !line.ends_with("GSC SOURCE") && !line.ends_with("CSC SOURCE") && !line.ends_with("xensik/gsc-tool") {
            break;
        }
        text = &text[end + 1..];
    }
    let blank = if text.len() < data.len() { text.iter().take_while(|&&b| b == b'\r' || b == b'\n').count() } else { 0 };
    &text[blank..]
}

/// O código-fonte de um script compilado, com os bytes que o GSC Tool gravou.
pub fn decompile(name: &str, data: &[u8]) -> Result<Vec<u8>, RustyRarError> {
    let client = name.to_ascii_lowercase().ends_with(".csc");
    decompile_all(&[(client, data.to_vec())], &CancelToken::new())?.remove(0)
}

fn tool() -> Result<std::path::PathBuf, RustyRarError> {
    let mut slot = UNPACKED.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        let dir = TempDir::new()?;
        tools::unpack(dir.path(), &TOOL)?;
        *slot = Some(dir);
    }
    Ok(slot.as_ref().map(|d| d.path().join("gsc-tool.exe")).unwrap_or_default())
}

/// Compila scripts em texto para o BO2. Cada um vem com o caminho dele no jogo, que fica gravado no
/// resultado, e a extensão diz se é de servidor (`.gsc`) ou de cliente (`.csc`).
pub fn compile_all(scripts: &[(String, Vec<u8>)], cancel: &CancelToken) -> Result<Vec<Vec<u8>>, RustyRarError> {
    let exe = tool()?;
    let work = TempDir::new()?;
    for (name, data) in scripts {
        let to = crate::security::sanitize_extract_path(&work.path().join("in"), name)?;
        fs::create_dir_all(to.parent().unwrap_or(work.path()))?;
        fs::write(to, data)?;
    }
    let mut cmd = Command::new(&exe);
    cmd.args(["-m", "comp", "-g", "t6", "-s", "pc", "in"]);
    let (_, log) = tools::run(&mut cmd, work.path(), Some(Duration::from_secs(300)), cancel)?;
    scripts
        .iter()
        .map(|(name, _)| {
            let made = work.path().join("compiled").join("t6").join(name);
            fs::read(made).ok().filter(|b| is_compiled(b)).ok_or_else(|| {
                let file = name.rsplit('/').next().unwrap_or(name);
                let errors: Vec<&str> = log.lines().filter(|l| l.contains("ERROR")).collect();
                let why = errors.iter().find(|l| l.contains(file)).or(errors.first()).copied().unwrap_or_default();
                let why = why.trim_start_matches("[ERROR]:").trim_start_matches("compiler:").trim_start_matches("in/");
                let why = why.split(" at in/").next().unwrap_or(why);
                RustyRarError::Other(t!("O script {name} tem um erro e não foi compilado. {why}", "The script {name} has an error and was not compiled. {why}"))
            })
        })
        .collect()
}

/// Descompila vários de uma vez. Cada entrada diz se o script é de cliente (`.csc`).
pub fn decompile_all(scripts: &[(bool, Vec<u8>)], cancel: &CancelToken) -> Result<Vec<Result<Vec<u8>, RustyRarError>>, RustyRarError> {
    let exe = tool()?;
    let work = TempDir::new()?;
    let file = |i: usize| format!("{i}.{}", if scripts[i].0 { "csc" } else { "gsc" });
    fs::create_dir(work.path().join("in"))?;
    for (i, (_, data)) in scripts.iter().enumerate() {
        fs::write(work.path().join("in").join(file(i)), data)?;
    }
    let run = |input: &str, fix: bool, limit: u64| {
        let mut cmd = Command::new(&exe);
        cmd.args(["-m", "decomp", "-g", "t6", "-s", "pc"]);
        if fix {
            cmd.arg("--t6fixup");
        }
        tools::run(cmd.arg(input), work.path(), Some(Duration::from_secs(limit)), cancel)
    };
    match run("in", false, 300) {
        Err(RustyRarError::Cancelled) => return Err(RustyRarError::Cancelled),
        // Um script estragado pode derrubar o lote; os que faltarem são tentados um a um.
        _ => {}
    }
    (0..scripts.len())
        .map(|i| {
            cancel.check()?;
            let out = work.path().join("decompiled").join("t6").join(file(i));
            let read = |p: &Path| fs::read(p).ok().filter(|b| !b.is_empty()).map(|b| without_header(&b).to_vec());
            if let Some(text) = read(&out) {
                return Ok(Ok(text));
            }
            let mut log = String::new();
            for fix in [false, true] {
                match run(&format!("in/{}", file(i)), fix, 20) {
                    Err(RustyRarError::Cancelled) => return Err(RustyRarError::Cancelled),
                    Ok((_, l)) => log = l,
                    Err(e) => log = e.to_string(),
                }
                if let Some(text) = read(&out) {
                    return Ok(Ok(text));
                }
            }
            let why = log.lines().find(|l| l.contains("ERROR")).unwrap_or_default().trim_start_matches("[ERROR]:");
            let why = why.split(" at in").next().unwrap_or_default();
            Ok(Err(RustyRarError::Other(t!("O script não pôde ser descompilado. {why}", "This script could not be decompiled. {why}"))))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_codigo_sai_sem_o_cabecalho() {
        let cut = |t: &str| String::from_utf8(without_header(t.as_bytes()).to_vec()).unwrap();
        assert_eq!(cut("// T6 GSC SOURCE\n// Generated by https://github.com/xensik/gsc-tool\n#include x;\n"), "#include x;\n");
        assert_eq!(cut("// T6 CSC SOURCE\r\n// Decompiled by https://github.com/xensik/gsc-tool\r\n\r\nmain()"), "main()");
        assert_eq!(cut("// T6 GSC SOURCE\n// Generated by https://github.com/xensik/gsc-tool\n"), "");
        assert_eq!(cut("// meu\n// T6 GSC SOURCE\n"), "// meu\n// T6 GSC SOURCE\n");

        // Ida e volta pelo GSC Tool, com um script vazio também.
        let texts = [("maps/mp/a.gsc", "main()\r\n{\r\n    x = \"a\u{e9}\";\r\n}\r\n"), ("vazio.csc", "")];
        let bytes: Vec<_> = texts.iter().map(|(n, t)| (n.to_string(), codrar_formats::text::Form::new(true).write(t).unwrap())).collect();
        let made = compile_all(&bytes, &CancelToken::new()).unwrap();
        let back = decompile("a.gsc", &made[0]).unwrap();
        assert!(back.starts_with(b"main()") && back.windows(3).any(|w| w == b"a\xe9\""), "{}", String::from_utf8_lossy(&back));
        assert_eq!((decompile("vazio.csc", &made[1]).unwrap(), name(&made[0])), (Vec::new(), Some("maps/mp/a.gsc".into())));
        close();
    }
}
