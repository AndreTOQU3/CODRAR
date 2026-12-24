//! O editor de scripts e de outros textos, na parte de baixo da janela. Um script compilado aparece descompilado, e
//! salvar compila de novo. Num pacote, salvar cria uma mudança que ainda falta aplicar.
use crate::app::{App, Dialog, Msg, Row, Task, Waiting, file_name, sentence};
use crate::edit::{Act, Edit, Write, counted};
use crate::fields::{self, Fields};
use crate::grid::Grid;
use crate::jump;
use crate::suggest::{self, Item, Own, Scripts};
use crate::tabs::{After, Reading};
use crate::theme;
use eframe::egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, vec2};
use rustyrar_core::change::{NewItem, Stamp, new_item, rewritable, stamp};
use rustyrar_core::cod::fastfile::Game;
use rustyrar_core::cod::text::{self, Form};
use rustyrar_core::cod::{lang::tr, t};
use rustyrar_core::*;
use std::path::{Path, PathBuf};

/// Acima disso a digitação ficaria lenta.
const LIMIT: usize = 2 << 20;
/// Acima disso o texto fica de uma cor só.
const COLORED: usize = 1 << 20;
/// Quantos textos escolhidos na lista abrem de uma vez.
const AT_ONCE: usize = 30;

/// Os tipos de texto que o botão + cria.
pub const TYPES: [(&str, &str, &str); 19] = [
    ("gsc", "Script do servidor", "Server script"),
    ("csc", "Script do cliente", "Client script"),
    ("json", "Dados", "Data"),
    ("cfg", "Configuração", "Settings"),
    ("csv", "Tabela", "Table"),
    ("txt", "Texto", "Text"),
    ("menu", "Menu do jogo", "Game menu"),
    ("str", "Textos traduzidos", "Translated text"),
    ("vision", "Cores da tela", "Screen colors"),
    ("lua", "Script Lua", "Lua script"),
    ("atr", "Árvore de animações", "Animation tree"),
    ("shock", "Efeito de choque", "Shock effect"),
    ("rmb", "Vibração", "Vibration"),
    ("graph", "Gráfico", "Graph"),
    ("sun", "Sol", "Sun"),
    ("arena", "Lista de mapas", "Map list"),
    ("def", "Definições", "Definitions"),
    ("xml", "XML", "XML"),
    ("ini", "Configuração", "Settings"),
];

/// Um texto aberto, que fica numa aba.
pub struct Editor {
    /// O pacote, ou o próprio arquivo do disco quando `entry` é vazio.
    pub file: PathBuf,
    pub entry: Option<String>,
    password: Option<String>,
    pub text: String,
    /// O texto que está gravado, e o que está sendo gravado agora.
    saved: String,
    sending: Option<String>,
    form: Form,
    /// O nome gravado no script, que é compilado ao salvar.
    compiled: Option<String>,
    /// Por que ele não pode ser gravado.
    locked: Option<String>,
    /// Ainda não está no pacote: entra quando for salvo.
    draft: bool,
    /// Vira mais de um item no pacote, com outros nomes.
    many: bool,
    pub error: Option<String>,
    /// Como o arquivo do disco estava quando foi lido.
    stamp: Option<Stamp>,
    /// A marca do conteúdo gravado. Sem ela, não se sabe se é o deste texto.
    print: Option<u64>,
    changed: bool,
    id: egui::Id,
    focus: bool,
    /// Linha e coluna para onde o cursor vai.
    target: Option<(usize, usize)>,
    /// O trecho que vai ficar selecionado, em letras.
    select: Option<(usize, usize)>,
    /// O último trecho selecionado. O egui desmancha a seleção quando o cursor sai do texto.
    kept: Option<(usize, usize)>,
    /// Onde o cursor está.
    at: (usize, usize),
    pub serial: u64,
    game: Option<Game>,
    list: Option<Suggestions>,
    pub grid: Grid,
    fields: Fields,
}

/// A lista do preenchimento automático que está aberta.
struct Suggestions {
    /// Onde a palavra começa e onde o cursor está, em letras.
    from: usize,
    to: usize,
    items: Vec<Item>,
    chosen: usize,
    /// A escolha mudou pelo teclado: a lista rola até ela.
    follow: bool,
}

/// Um arquivo lido, pronto para editar.
pub struct Loaded {
    /// Vazio se o conteúdo é o mesmo que a aba já mostra.
    text: Option<Text>,
    locked: Option<String>,
    stamp: Option<Stamp>,
    print: Option<u64>,
}

struct Text {
    text: String,
    form: Form,
    compiled: Option<String>,
}

/// A janela de criar um arquivo.
pub struct NewFile {
    pub ext: String,
    pub name: String,
    /// Pasta que recebe o arquivo, no pacote ou no disco.
    folder: String,
    /// Onde ele vai ficar, ou por que não dá.
    place: Result<NewItem, String>,
}

fn extension(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.rsplit_once('.').map_or(String::new(), |x| x.1.to_lowercase())
}

/// O texto vai para onde os jogos leem um byte por letra.
fn for_game(file: &Path, name: &str) -> bool {
    let ext = extension(name);
    let package = detect_format(file).is_ok_and(|f| f == ArchiveFormat::FastFile) || extension(&file.to_string_lossy()) == "iwd";
    ext != "json" && (package || matches!(ext.as_str(), "gsc" | "csc" | "menu" | "str" | "cfg" | "csv" | "vision" | "arena"))
}

/// O conteúdo de um item do pacote ou de um arquivo do disco, com a marca dele.
fn raw(file: &Path, entry: Option<&str>, password: Option<&str>) -> Result<(Vec<u8>, Option<Stamp>, u64), RustyRarError> {
    use std::hash::{DefaultHasher, Hasher};
    let (stamp, size) = if entry.is_some() { (None, 0) } else { stamp(file).map(|s| (Some(s), s.0))? };
    let (data, total) = match entry {
        Some(e) => read_entry(file, e, password, LIMIT)?,
        None if size > LIMIT as u64 => (Vec::new(), size),
        None => (std::fs::read(file)?, size),
    };
    if total > LIMIT as u64 {
        return Err(RustyRarError::Other(tr("Este arquivo é grande demais para o editor.", "This file is too large for the editor.").to_owned()));
    }
    let mut hash = DefaultHasher::new();
    hash.write(&data);
    Ok((data, stamp, hash.finish()))
}

/// A marca do que acabou de ser gravado.
pub fn print(w: &Write, password: Option<&str>) -> Option<u64> {
    raw(&w.archive, w.entry.as_deref(), password).ok().map(|r| r.2)
}

/// Lê um texto. `known` é a marca do conteúdo que a aba já mostra.
fn load(file: &Path, entry: Option<&str>, password: Option<&str>, known: Option<u64>) -> Result<Loaded, RustyRarError> {
    let (data, stamp, print) = raw(file, entry, password)?;
    let name = entry.map_or_else(|| file.to_string_lossy().replace('\\', "/"), str::to_owned);
    let locked = match entry {
        Some(e) => rewritable(file, e).err().map(|e| sentence(&e.to_string())),
        None => std::fs::metadata(file)?.permissions().readonly().then(|| tr("Este arquivo está marcado como somente leitura no Windows.", "This file is marked as read-only in Windows.").to_owned()),
    };
    let done = |text: Option<Text>| Ok(Loaded { text, locked, stamp, print: Some(print) });
    if known == Some(print) {
        return done(None);
    }
    if gsc::is_compiled(&data) {
        let own = gsc::name(&data).unwrap_or_else(|| name.rsplit('/').next().unwrap_or(&name).to_owned());
        let source = gsc::decompile(&name, &data)?;
        let form = Form { crlf: false, ..Form::new(true) };
        return done(Some(Text { text: text::decode(&source).replace("\r\n", "\n"), form, compiled: Some(own) }));
    }
    match text::read(gsc::without_header(&data), for_game(file, &name)) {
        Some((text, form)) => {
            let form = if data.is_empty() { Form::new(for_game(file, &name)) } else { form };
            done(Some(Text { text, form, compiled: None }))
        }
        None => Err(RustyRarError::Other(tr("Este arquivo não é um texto, então o editor não abre ele.", "This file is not text, so the editor cannot open it.").to_owned())),
    }
}

impl Editor {
    fn new(file: PathBuf, entry: Option<String>, password: Option<String>, serial: u64, t: Text) -> Self {
        Self {
            game: suggest::game_of(&file),
            serial,
            list: None,
            grid: Grid::default(),
            fields: Fields::default(),
            file,
            entry,
            password,
            saved: t.text.clone(),
            text: t.text,
            sending: None,
            form: t.form,
            compiled: t.compiled,
            locked: None,
            draft: false,
            many: false,
            error: None,
            stamp: None,
            print: None,
            changed: false,
            id: egui::Id::unique(("editor", serial)),
            focus: true,
            target: Some((1, 1)),
            select: None,
            kept: None,
            at: (1, 1),
        }
    }

    /// Há texto que ainda não foi salvo.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// O mesmo, contando com um arquivo novo que ainda não entrou no pacote.
    pub fn unsaved(&self) -> bool {
        self.changed || self.draft
    }

    /// Os nomes que a lista do preenchimento automático mostra.
    #[cfg(test)]
    pub fn suggestions(&self) -> Vec<String> {
        self.list.iter().flat_map(|l| &l.items).map(|i| i.label.clone()).collect()
    }

    /// Volta para o texto, com o cursor onde ele estava.
    pub fn focus(&mut self) {
        self.focus = true;
        self.list = None;
    }

    /// O cursor está neste texto.
    pub fn focused(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(self.id)) || self.in_grid(ctx)
    }

    /// O teclado está na grade de uma tabela.
    pub fn in_grid(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(self.id.with("grade")))
    }

    /// Uma tabela, que pode aparecer em grade.
    fn table(&self) -> bool {
        extension(&self.path()) == "csv" && self.text.len() <= COLORED
    }

    /// Começo e fim do que está selecionado, em letras.
    pub fn chosen(&self, ctx: &egui::Context) -> Option<(usize, usize)> {
        let range = egui::TextEdit::load_state(ctx, self.id)?.cursor.char_range()?;
        let (a, b) = (range.primary.index.0, range.secondary.index.0);
        let kept = self.kept.filter(|k| a == b && (b == k.0 || b == k.1) && !self.focused(ctx));
        Some(kept.unwrap_or((a.min(b), a.max(b))))
    }

    /// Antes de o cursor sair do texto, guarda o que está selecionado.
    pub fn keep(&mut self, ctx: &egui::Context) {
        self.kept = self.chosen(ctx);
    }

    /// O texto selecionado, se for só um pedaço de uma linha.
    pub fn chosen_text(&self, ctx: &egui::Context) -> Option<String> {
        let (a, b) = self.chosen(ctx).filter(|(a, b)| a < b && b - a <= 200)?;
        let text: String = self.text.chars().skip(a).take(b - a).collect();
        (!text.contains('\n')).then_some(text)
    }

    /// Seleciona um trecho e rola até ele, sem tirar o cursor de onde está.
    pub fn choose(&mut self, from: usize, to: usize) {
        (self.select, self.kept) = (Some((from, to)), Some((from, to)));
        self.target = None;
    }

    /// Vai para uma linha e coluna, com `size` letras selecionadas.
    pub fn go(&mut self, to: (usize, usize), size: usize) {
        let from = index(&self.text, to);
        self.choose(from, (from + size).min(self.text.chars().count()));
        self.focus();
    }

    /// Troca o texto inteiro. Ctrl+Z volta ao de antes.
    pub fn rewrite(&mut self, ctx: &egui::Context, text: String) {
        if let Some(mut state) = egui::TextEdit::load_state(ctx, self.id) {
            let mut undoer = state.undoer();
            undoer.add_undo(&(state.cursor.char_range().unwrap_or_default(), self.text.clone()));
            state.set_undoer(undoer);
            egui::TextEdit::store_state(ctx, self.id, state);
        }
        self.text = text;
        self.changed = self.text != self.saved;
        self.error = None;
        self.list = None;
    }

    /// O texto que não foi salvo é deixado de lado, e o que a biblioteca guarda dele também.
    pub fn abandon(&mut self, ctx: &egui::Context) {
        self.text.clone_from(&self.saved);
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(self.id));
    }

    pub fn path(&self) -> String {
        self.entry.clone().unwrap_or_else(|| self.file.to_string_lossy().replace('\\', "/"))
    }

    pub fn name(&self) -> String {
        self.path().rsplit('/').next().unwrap_or_default().to_owned()
    }

    /// A última pasta do caminho. Na raiz de um pacote, é o próprio pacote.
    pub fn folder(&self) -> String {
        self.path().rsplit('/').nth(1).map_or_else(|| file_name(&self.file), str::to_owned)
    }

    /// O caminho inteiro, do disco até o item do pacote.
    pub fn address(&self) -> String {
        let file = self.file.display().to_string();
        self.entry.as_ref().map_or(file.clone(), |e| format!("{file} › {}", e.replace('/', " › ")))
    }

    /// De onde vêm os outros scripts que este pode chamar: o pacote, ou a pasta do disco.
    pub fn home(&self) -> &Path {
        if self.entry.is_some() { &self.file } else { self.file.parent().unwrap_or(&self.file) }
    }

    pub fn password(&self) -> Option<String> {
        self.password.clone()
    }

    /// Um script do servidor (`false`) ou do cliente (`true`).
    pub fn client(&self) -> Option<bool> {
        match extension(&self.path()).as_str() {
            "gsc" => Some(false),
            "csc" => Some(true),
            _ => None,
        }
    }

    /// Um arquivo do disco, ou que ainda não está no pacote, é salvo sozinho.
    pub fn alone(&self) -> bool {
        self.entry.is_none() || self.draft
    }

    /// O que falta gravar, ou por que não dá. Sem explicação, ela está na própria aba.
    fn writing(&mut self) -> Result<Write, Option<String>> {
        if self.locked.is_some() {
            return Err(self.locked.clone());
        }
        let name = self.name();
        if !self.changed && !(self.draft && !self.text.is_empty()) {
            return Err(Some(if self.draft {
                tr("Escreva o conteúdo antes de salvar.", "Write the content before saving.").into()
            } else {
                t!("Nada mudou em {name} desde a última vez que você salvou.", "Nothing changed in {name} since you last saved it.")
            }));
        }
        let data = self.form.write(&self.text).map_err(|c| {
            let line = self.text.split('\n').position(|l| l.contains(c)).unwrap_or_default();
            let column = self.text.split('\n').nth(line).and_then(|l| l.chars().position(|x| x == c)).unwrap_or_default();
            self.target = Some((line + 1, column + 1));
            self.error = Some(t!("A letra {c}, na linha {}, não existe nos textos do jogo. Troque por outra.", "The letter {c}, on line {}, does not exist in game text. Use another one.", line + 1));
            None
        })?;
        if self.entry.is_none() {
            let now = stamp(&self.file).ok();
            if now.is_some() && now != self.stamp {
                self.stamp = now;
                self.error = Some(tr("Outro programa mudou este arquivo depois que você abriu. Salve de novo para passar por cima.", "Another program changed this file after you opened it. Save again to overwrite it.").into());
                return Err(None);
            }
        }
        self.error = None;
        self.sending = Some(self.text.clone());
        // Num FF, quem compila é a própria inserção, com o nome do item.
        let compile = self.compiled.clone().filter(|_| self.entry.is_none() || !detect_format(&self.file).is_ok_and(|f| f == ArchiveFormat::FastFile));
        Ok(Write { archive: self.file.clone(), entry: self.entry.clone(), name, data, compile, new: false })
    }

    /// É o texto que está aqui.
    pub fn wrote(&self, w: &Write) -> bool {
        !w.new && w.entry == self.entry && w.archive == self.file
    }
}

/// A linha e a coluna de um erro no arquivo `name`. O compilador de scripts diz "x.gsc:4:9: unexpected token", o Linker
/// diz "ui/x.menu L4:9 Expected" e o leitor de JSON diz "at line 4, column 9".
fn position(error: &str, name: &str) -> Option<(usize, usize)> {
    let pair = |a: &str, b: &str| {
        let digits = |s: &str| s[..s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len())].parse().ok();
        Some((digits(a)?, digits(b)?))
    };
    let parts: Vec<&str> = error.split(':').collect();
    let after = |mark: &str, between: &str| error.split_once(mark).and_then(|x| x.1.split_once(between)).and_then(|(a, b)| pair(a, b));
    let script = parts.windows(2).find_map(|p| Some((p[0].parse().ok()?, p[1].parse().ok()?)));
    script.or_else(|| after(&format!("{name} L"), ":")).or_else(|| after("at line ", ", column "))
}

/// De qual dos textos salvos juntos um erro fala: pelo caminho no pacote, pelo caminho sem o tipo do item ou só pelo nome.
fn blamed(error: &str, sent: &[&Editor]) -> usize {
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    let named = |name: &str| !name.is_empty() && error.match_indices(name).any(|(i, _)| !error[..i].ends_with(|c| part(c) || c == '.') && !error[i + name.len()..].starts_with(part));
    let short = |e: &Editor| e.path().split_once('/').map_or_else(String::new, |x| x.1.to_owned());
    let ways: [&dyn Fn(&Editor) -> String; 3] = [&Editor::path, &short, &Editor::name];
    // O caminho de um pode ser o final do caminho de outro: o mais comprido é o certo.
    ways.iter().find_map(|way| (0..sent.len()).filter(|&i| named(&way(sent[i]))).max_by_key(|&i| way(sent[i]).len())).unwrap_or_default()
}

/// A posição do cursor, em letras, de uma linha e coluna que começam em 1.
fn index(text: &str, (line, column): (usize, usize)) -> usize {
    let mut at = 0;
    for (i, l) in text.split('\n').enumerate() {
        let size = l.chars().count();
        if i + 1 >= line {
            return at + (column.max(1) - 1).min(size);
        }
        at += size + 1;
    }
    at.saturating_sub(1)
}

impl App {
    /// Abre um item da lista no editor. Só com o modo de edição ligado.
    pub fn edit(&mut self, row: &Row) {
        if !self.cfg.edit_mode {
            self.status = tr("Ligue o Modo de edição, na barra de cima, para abrir arquivos no editor.", "Turn on Edit mode, in the top bar, to open files in the editor.").into();
            return;
        }
        if row.empty {
            self.status = tr("Este item é só uma referência: o conteúdo está em outro pacote do jogo.", "This item is only a reference: its content is in another game package.").into();
            return;
        }
        let (file, entry) = match &self.doc {
            Some(d) => (d.path.clone(), Some(row.path.clone())),
            None => (PathBuf::from(&row.path), None),
        };
        self.open_text(file, entry);
    }

    /// Abre os textos escolhidos na lista, cada um numa aba.
    pub fn edit_chosen(&mut self) {
        let rows: Vec<Row> = self.rows.iter().filter(|r| r.kind.in_editor() && self.selected.contains(&r.path)).cloned().collect();
        rows.iter().take(AT_ONCE).for_each(|r| self.edit(r));
        if rows.len() > AT_ONCE {
            self.tabs.refused.push(t!("Abrem {AT_ONCE} arquivos de cada vez. Os outros {} ficaram de fora.", "{AT_ONCE} files open at a time. The other {} were left out.", rows.len() - AT_ONCE));
            if self.tabs.queue.is_empty() {
                self.read_next();
            }
        }
    }

    /// Abre um texto do pacote ou do disco com um trecho dele selecionado.
    pub fn open_at(&mut self, file: PathBuf, entry: Option<String>, to: (usize, usize), size: usize) {
        match self.tabs.find(&file, entry.as_deref()) {
            Some(serial) => {
                self.show_tab(serial);
                self.tabs.all[self.tabs.at].go(to, size);
            }
            None => {
                self.tabs.goto = Some((file.clone(), entry.clone(), to, size));
                self.load_text(file, entry, None);
            }
        }
    }

    /// Abre um texto numa aba nova, ou vai para a aba em que ele já está.
    pub fn open_text(&mut self, file: PathBuf, entry: Option<String>) {
        match self.tabs.find(&file, entry.as_deref()) {
            Some(serial) => self.show_tab(serial),
            None => self.load_text(file, entry, None),
        }
    }

    /// Põe um texto na fila, para ser lido fora da linha da janela. Com `tab`, é o que essa aba já mostra.
    fn load_text(&mut self, file: PathBuf, entry: Option<String>, tab: Option<u64>) {
        let queue = &mut self.tabs.queue;
        // Quem já está sendo lido pode ter vindo de antes da última mudança.
        if queue.iter().skip(usize::from(tab.is_some())).any(|r| (&r.file, &r.entry, r.tab) == (&file, &entry, tab)) {
            return;
        }
        queue.push_back(Reading { file, entry, tab, version: None });
        if queue.len() == 1 {
            self.read_next();
        }
    }

    fn read_next(&mut self) {
        let Some(r) = self.tabs.queue.front_mut() else {
            if !self.tabs.refused.is_empty() {
                self.status = std::mem::take(&mut self.tabs.refused).join("  ");
            }
            return;
        };
        r.version = pending::version(&r.file);
        let (file, entry, tab) = (r.file.clone(), r.entry.clone(), r.tab);
        let own = self.tabs.all.iter().filter(|e| e.file == file).find_map(|e| e.password.clone());
        let password = self.doc.as_ref().filter(|d| d.path == file).and_then(|d| d.password.clone()).or(own);
        let known = tab.and_then(|s| self.tabs.get(s)?.print);
        if tab.is_none() {
            let name = entry.as_deref().map_or_else(|| file_name(&file), |e| e.rsplit('/').next().unwrap_or(e).to_owned());
            self.status = t!("Abrindo {name}…", "Opening {name}…");
        }
        self.spawn(move || {
            let result = load(&file, entry.as_deref(), password.as_deref(), known);
            Msg::Text { password, result }
        });
    }

    /// O primeiro da fila foi lido.
    pub fn text_loaded(&mut self, password: Option<String>, result: Result<Loaded, RustyRarError>) {
        let Some(r) = self.tabs.queue.pop_front() else { return };
        match (result, r.tab) {
            (Ok(l), Some(serial)) => {
                // O cursor fica onde estava.
                if let Some(e) = self.tabs.get_mut(serial).filter(|e| !e.changed) {
                    (e.locked, e.stamp, e.print) = (l.locked, l.stamp, l.print);
                    if let Some(t) = l.text {
                        e.saved.clone_from(&t.text);
                        (e.text, e.form, e.compiled, e.error) = (t.text, t.form, t.compiled, None);
                    }
                }
            }
            (Err(why), Some(serial)) => {
                if let Some(name) = self.tabs.get(serial).filter(|e| !e.changed).map(Editor::name) {
                    self.tabs.close(&self.ctx, &[serial]);
                    // Se ele só saiu do lugar, não há o que explicar.
                    let gone = matches!(&why, RustyRarError::EntryNotFound(_)) || matches!(&why, RustyRarError::Io(e) if e.kind() == std::io::ErrorKind::NotFound);
                    if !gone {
                        self.tabs.refused.push(format!("{name}: {}", sentence(&why.to_string())));
                    }
                }
            }
            (Ok(l), None) => {
                self.status.clear();
                if let Some(t) = l.text {
                    let serial = self.tabs.number();
                    let e = Editor::new(r.file.clone(), r.entry.clone(), password, serial, t);
                    let mut e = Editor { locked: l.locked, stamp: l.stamp, print: l.print, ..e };
                    // Quem veio do jogo por uma busca não está ali para ser mudado.
                    if e.entry.is_some() && self.doc.as_ref().is_none_or(|d| d.path != e.file) && games::of(&e.file).is_some_and(|r| games::is_game(&r)) {
                        e.locked = Some(tr("Este script é do próprio jogo e aqui só dá para ler. Para mudar, copie para o seu mod.", "This script belongs to the game itself and is read-only here. To change it, copy it to your mod.").into());
                    }
                    if let Some((.., to, size)) = self.tabs.goto.take_if(|g| (&g.0, &g.1) == (&r.file, &r.entry)) {
                        e.go(to, size);
                    }
                    self.tabs.push(e);
                    self.read_scripts(serial);
                    if r.version != pending::version(&r.file) {
                        self.load_text(r.file, r.entry, Some(serial));
                    }
                }
            }
            (Err(e), None) => {
                self.status.clear();
                let wrong = matches!(e, RustyRarError::InvalidPassword);
                match r.entry {
                    Some(entry) if wrong || matches!(e, RustyRarError::PasswordRequired) => {
                        // Os outros textos deste pacote esperam a mesma senha.
                        let mut wait = vec![entry];
                        self.tabs.queue.retain(|x| {
                            let same = x.tab.is_none() && x.file == r.file;
                            wait.extend(x.entry.clone().filter(|_| same));
                            !same
                        });
                        self.dialog = Some(Dialog::Password { wait: Waiting::Text(r.file, wait), text: String::new(), wrong });
                    }
                    entry => {
                        let name = entry.map_or_else(|| file_name(&r.file), |e| e.rsplit('/').next().unwrap_or(&e).to_owned());
                        self.tabs.refused.push(format!("{name}: {}", sentence(&e.to_string())));
                    }
                }
            }
        }
        self.read_next();
    }

    /// Procura as funções dos scripts do pacote, ou da pasta, para o preenchimento automático. Enquanto isso, já dá para escrever.
    pub fn read_scripts(&mut self, serial: u64) {
        let Some(e) = self.tabs.get(serial).filter(|_| self.cfg.autocomplete) else { return };
        let Some(client) = e.client() else { return };
        let (file, home, password, version) = (e.file.clone(), e.home().to_path_buf(), e.password.clone(), pending::version(&e.file));
        let disk = e.entry.is_none();
        if !disk && self.doc.as_ref().is_none_or(|d| d.path != file) {
            return;
        }
        match self.tabs.scripts.iter_mut().find(|s| s.home == home && s.client == client) {
            Some(s) if s.version == version && (s.busy || !disk) => return,
            Some(s) => (s.version, s.busy) = (version.clone(), true),
            None => self.tabs.scripts.push(Scripts { home: home.clone(), client, version: version.clone(), busy: true, own: Own::default() }),
        }
        let entries = self.doc.as_ref().filter(|_| !disk).map(|d| d.listing.entries.iter().filter(|x| !x.is_dir && x.method.as_deref() != Some("Referência")).map(|x| x.path.clone()).collect());
        self.spawn(move || {
            let own = suggest::read(&file, password.as_deref(), entries, client);
            Msg::Scripts(Scripts { home, client, version, busy: false, own })
        });
    }

    pub fn scripts_read(&mut self, new: Scripts) {
        let t = &mut self.tabs;
        let Some(s) = t.scripts.iter_mut().find(|s| (&s.home, s.client, &s.version) == (&new.home, new.client, &new.version)) else { return };
        *s = new;
        // O que a pessoa escreveu e ainda não salvou vale mais do que está no pacote.
        for i in 0..t.all.len() {
            if i != t.at && t.all[i].changed {
                t.learn(i);
            }
        }
    }

    /// Outra mudança mexeu no que está nas abas. O texto que a pessoa já mudou fica como está.
    pub fn text_outdated(&mut self, changed: &[PathBuf]) {
        let stale = |e: &&Editor| match e.entry {
            Some(_) => changed.contains(&e.file),
            None => stamp(&e.file).ok() != e.stamp,
        };
        let free = self.tabs.all.iter().filter(|e| !e.changed && !e.draft && !e.many && e.sending.is_none());
        let again: Vec<_> = free.filter(stale).map(|e| (e.file.clone(), e.entry.clone(), e.serial)).collect();
        for (file, entry, serial) in again {
            self.load_text(file, entry, Some(serial));
        }
    }

    /// Ctrl+S: com o editor em uso, salva o texto dele. Fora dele, aplica as alterações.
    pub fn save_or_apply(&mut self) {
        let used = self.tabs.current().filter(|e| e.changed || self.ctx.memory(|m| m.has_focus(e.id))).map(|e| e.serial);
        match used {
            Some(serial) => self.save_texts(vec![serial], None),
            None => self.apply(),
        }
    }

    /// Salva o texto de uma aba, ou de várias do mesmo pacote. Um script entra compilado. `after` vem quando isso der certo.
    pub fn save_texts(&mut self, which: Vec<u64>, after: Option<After>) {
        if self.job.is_some() || self.loading.is_some() {
            return;
        }
        if !self.cfg.edit_mode {
            self.status = tr("Ligue o Modo de edição, na barra de cima, para salvar o que está no editor.", "Turn on Edit mode, in the top bar, to save what is in the editor.").into();
            return;
        }
        let mut writes = Vec::new();
        for &serial in &which {
            match self.tabs.get_mut(serial).map(Editor::writing) {
                Some(Ok(w)) => writes.push(w),
                Some(Err(why)) => {
                    // O motivo pode estar numa aba que não aparece.
                    self.text_settled();
                    self.status = why.unwrap_or_default();
                    return self.show_tab(serial);
                }
                None => {}
            }
        }
        let Some(e) = which.first().and_then(|&s| self.tabs.get(s)) else { return };
        let names: Vec<String> = writes.iter().map(|w| w.name.clone()).collect();
        let mut edit = Edit::new(if e.draft { Act::Create } else { Act::Edit }, counted(&names), &e.file);
        if let Some(entry) = &e.entry {
            let folder = entry.rsplit_once('/').map_or("", |x| x.0).to_owned();
            let existing = if e.draft { self.existing() } else { Existing::Replace };
            edit.change = Some(ChangeOptions { archive: e.file.clone(), folder, exact: true, keep_text: true, existing, password: e.password.clone(), ..Default::default() });
        }
        edit.write = writes;
        self.tabs.after = after.map(|a| (which, a));
        self.run(Task::Edit(Box::new(edit)));
    }

    /// Antes de reabrir o pacote: o texto de cada aba é o que acabou de ser gravado.
    pub fn text_saved(&mut self, edit: &Edit, prints: &[Option<u64>]) {
        for (w, print) in edit.write.iter().zip(prints) {
            let Some(e) = self.tabs.all.iter_mut().find(|e| e.wrote(w)) else { continue };
            e.saved = e.sending.get_or_insert_with(|| e.text.clone()).clone();
            e.changed = e.text != e.saved;
            (e.draft, e.error, e.focus, e.print) = (false, None, true, *print);
            e.stamp = if e.entry.is_none() { stamp(&e.file).ok() } else { None };
        }
    }

    pub fn text_settled(&mut self) {
        self.tabs.all.iter_mut().for_each(|e| e.sending = None);
    }

    /// O texto não pôde ser salvo: o motivo aparece na própria aba, com o cursor no lugar do erro.
    pub fn text_failed(&mut self, edit: &Edit, why: &RustyRarError) -> bool {
        // Se a pessoa aceitar substituir, o que ela pediu continua depois.
        let asks = matches!(why, RustyRarError::Replaces { .. });
        if !asks {
            self.tabs.after = None;
        }
        self.text_settled();
        let sent: Vec<&Editor> = self.tabs.all.iter().filter(|e| edit.write.iter().any(|w| e.wrote(w))).collect();
        let Some(serial) = sent.get(blamed(&why.to_string(), &sent)).map(|e| e.serial) else { return false };
        let Some(e) = self.tabs.get_mut(serial) else { return false };
        let shown = !asks && !matches!(why, RustyRarError::Cancelled | RustyRarError::PasswordRequired | RustyRarError::InvalidPassword);
        if shown {
            let why = sentence(&why.to_string());
            e.target = position(&why, &e.name()).or(e.target);
            self.status = t!("{} não foi salvo. O motivo está no editor.", "{} was not saved. The reason is in the editor.", e.name());
            e.error = Some(why);
        }
        if shown || edit.write.len() == 1 {
            self.show_tab(serial);
        }
        shown
    }

    // ---- criar ----

    /// Por que não dá para criar um arquivo aqui, se for o caso.
    pub fn cannot_create(&self) -> Option<&'static str> {
        if !self.cfg.edit_mode {
            return Some(tr("Ligue o Modo de edição", "Turn on Edit mode"));
        }
        let format = self.doc.as_ref()?.listing.format;
        match format {
            ArchiveFormat::Ipak => Some(tr("Este tipo de pacote só guarda imagens", "This type of package only holds images")),
            ArchiveFormat::SoundBank => Some(tr("Este tipo de pacote só guarda sons", "This type of package only holds sounds")),
            f if !f.supports_insert() => Some(tr("Este formato só pode ser lido", "This format can only be read")),
            _ => None,
        }
    }

    pub fn cannot_insert(&self) -> &'static str {
        if self.cfg.edit_mode { tr("Este formato só pode ser lido", "This format can only be read") } else { tr("Ligue o Modo de edição", "Turn on Edit mode") }
    }

    /// A pasta aberta, no pacote ou no disco.
    pub fn here(&self) -> String {
        if self.doc.is_some() { self.insert_folder() } else { self.folder.to_string_lossy().into_owned() }
    }

    /// A janela de criar um arquivo, com esta extensão, nesta pasta do pacote ou do disco.
    pub fn new_file(&mut self, ext: String, folder: String) {
        let mut n = NewFile { ext, name: String::new(), folder, place: Err(String::new()) };
        self.find_place(&mut n);
        self.dialog = Some(Dialog::NewFile(n));
    }

    /// Diz onde o arquivo vai ficar com o nome que está escrito.
    fn find_place(&self, n: &mut NewFile) {
        n.place = self.place(n);
    }

    fn place(&self, n: &NewFile) -> Result<NewItem, String> {
        let typed = n.name.trim().replace('\\', "/");
        let known = n.ext.is_empty() || extension(&typed) == n.ext;
        let name = if known { typed } else { format!("{typed}.{}", n.ext) };
        let parts: Vec<&str> = name.split('/').collect();
        if parts.iter().any(|p| p.is_empty() || p.starts_with('.') && p[1..].eq_ignore_ascii_case(&n.ext)) {
            return Err(String::new());
        }
        if parts.iter().any(|p| p.ends_with(['.', ' ']) || p.starts_with(' ') || p.chars().any(|c| c.is_control() || r#"<>:"|?*"#.contains(c))) {
            return Err(tr("Este nome tem uma letra que não pode ser usada.", "This name has a character that cannot be used.").into());
        }
        if security::sanitize_extract_path(Path::new("C:/"), &name).is_err() {
            return Err(tr("O Windows não aceita este nome.", "Windows does not accept this name.").into());
        }
        let taken = || Err(t!("Já existe um item com este nome em {}.", "There is already an item with this name in {}.", self.doc.as_ref().map_or_else(|| file_name(&self.folder), |d| file_name(&d.path))));
        let Some(d) = &self.doc else {
            let path = Path::new(&n.folder).join(name.replace('/', "\\"));
            return if path.exists() { taken() } else { Ok(NewItem { path: path.to_string_lossy().into_owned(), empty: true, many: false }) };
        };
        let item = new_item(&d.path, &n.folder, &name).map_err(|e| sentence(&e.to_string()))?;
        // No lugar de uma referência, o arquivo novo passa a ser o conteúdo dela.
        let there = d.listing.entries.iter().any(|e| e.path.eq_ignore_ascii_case(&item.path) && e.method.as_deref() != Some("Referência"));
        if there { taken() } else { Ok(item) }
    }

    /// Põe o arquivo vazio no lugar, com o aviso antes, e abre no editor.
    pub fn create(&mut self, item: NewItem) {
        let (path, what) = (item.path.clone(), counted(&[item.path.clone()]));
        let Some(d) = &self.doc else {
            let mut e = Edit::new(Act::Create, what.clone(), &self.folder);
            e.write = vec![Write { archive: PathBuf::from(&path), entry: None, name: what, data: Vec::new(), compile: None, new: true }];
            return self.run(Task::Edit(Box::new(e)));
        };
        let (file, password) = (d.path.clone(), d.password.clone());
        if !item.empty {
            // Vazio, este tipo não entra no pacote: ele espera o primeiro Ctrl+S.
            if let Some(serial) = self.tabs.find(&file, Some(&path)) {
                return self.show_tab(serial);
            }
            let serial = self.tabs.number();
            let form = Form::new(for_game(&file, &path));
            let e = Editor::new(file, Some(path), password, serial, Text { text: String::new(), form, compiled: None });
            self.tabs.push(Editor { draft: true, many: item.many, ..e });
            self.read_scripts(serial);
            self.status = t!("{what} entra no pacote quando você escrever o conteúdo e apertar Ctrl+S.", "{what} goes into the package once you write its content and press Ctrl+S.");
            return;
        }
        let mut e = Edit::new(Act::Create, what.clone(), &file);
        let folder = path.rsplit_once('/').map_or("", |x| x.0).to_owned();
        e.write = vec![Write { archive: file.clone(), entry: Some(path), name: what, data: Vec::new(), compile: None, new: true }];
        e.change = Some(ChangeOptions { archive: file, folder, exact: true, existing: Existing::Ask, password, ..Default::default() });
        self.warn(e);
    }

    /// Um arquivo criado vazio abre no editor.
    pub fn created(&mut self, w: &Write) {
        if w.new {
            self.open_text(w.archive.clone(), w.entry.clone());
        }
    }

    /// A janela que pede o nome. Devolve se ela continua aberta.
    pub fn new_file_form(&mut self, ui: &mut egui::Ui, n: &mut NewFile) -> (bool, Option<NewItem>) {
        let kind = if n.ext.is_empty() { tr("Criar um arquivo de texto", "Create a text file").to_owned() } else { t!("Criar um arquivo {}", "Create a {} file", n.ext.to_uppercase()) };
        ui.heading(kind);
        let mut enter = false;
        ui.horizontal(|ui| {
            ui.label(tr("Nome", "Name"));
            let hint = if n.ext.is_empty() { tr("exemplo.txt", "example.txt") } else { tr("exemplo", "example") };
            let suffix = if n.ext.is_empty() || extension(&n.name) == n.ext { String::new() } else { format!(".{}", n.ext) };
            let r = ui.add(egui::TextEdit::singleline(&mut n.name).hint_text(hint).suffix(RichText::new(suffix).color(theme::now().muted)).desired_width(f32::INFINITY));
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !r.has_focus() && !enter {
                r.request_focus();
            }
            if r.changed() {
                self.find_place(n);
            }
        });
        let muted = |t: String| RichText::new(t).color(theme::now().muted);
        match &n.place {
            Ok(item) => {
                let place = match &self.doc {
                    Some(d) => format!("{} › {}", file_name(&d.path), item.path.replace('/', " › ")),
                    None => item.path.clone(),
                };
                ui.add(egui::Label::new(muted(t!("Vai ficar em {place}", "It will be in {place}"))).wrap());
                if !item.empty {
                    ui.label(muted(tr("Este tipo não pode entrar vazio no pacote: ele abre no editor e entra quando você salvar.", "This type cannot go into the package empty: it opens in the editor and goes in when you save.").into()));
                }
            }
            Err(why) if why.is_empty() => {
                ui.label(muted(tr("Para criar dentro de uma pasta, escreva pasta/nome.", "To create it inside a folder, write folder/name.").into()));
            }
            Err(why) => {
                ui.label(RichText::new(why).color(theme::now().danger));
            }
        }
        ui.add_space(6.0);
        let mut out = (true, None);
        ui.horizontal(|ui| {
            let ready = n.place.as_ref().ok();
            if (ui.add_enabled(ready.is_some(), theme::primary(tr("Criar", "Create"))).clicked() || enter) && ready.is_some() {
                out = (false, ready.cloned());
            }
            if ui.button(tr("Cancelar", "Cancel")).clicked() {
                out.0 = false;
            }
        });
        out
    }

    // ---- desenho ----

    pub fn text_panel(&mut self, ui: &mut egui::Ui) {
        if self.tabs.all.is_empty() {
            return;
        }
        let most = (ui.available_height() - 200.0).max(150.0);
        let frame = egui::Frame::new().fill(theme::now().panel).inner_margin(egui::Margin::symmetric(10, 8));
        egui::Panel::bottom("editor").frame(frame).resizable(true).default_size(330.0).size_range(150.0..=most).show(ui, |ui| {
            self.tab_strip(ui);
            // A faixa pode ter fechado a última aba.
            if self.tabs.at < self.tabs.all.len() {
                let mut e = self.tabs.all.remove(self.tabs.at);
                let (serial, [save, turned, jump]) = (e.serial, self.text_pane(ui, &mut e));
                self.tabs.all.insert(self.tabs.at, e);
                if turned {
                    self.show_tab(serial);
                }
                if save {
                    self.save_texts(vec![serial], None);
                }
                if jump && self.job.is_none() {
                    self.jump();
                }
            }
        });
    }

    /// Devolve se o botão de salvar foi apertado, e se o preenchimento automático foi ligado ou desligado.
    fn text_pane(&mut self, ui: &mut egui::Ui, e: &mut Editor) -> [bool; 3] {
        let p = theme::now();
        let muted = |t: &str| RichText::new(t).color(p.muted);
        let can = e.locked.is_none() && self.cfg.edit_mode;
        let (mut save, mut turned, mut jump) = (false, false, false);
        // A busca marca os trechos no texto, então com ela aberta é ele que aparece.
        let weapon = fields::fits(&e.text);
        let grid = (e.table() && self.cfg.grid || weapon && self.cfg.fields) && !self.tabs.find.open;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tip = if can { tr("Salva o texto (Ctrl+S). Um script entra compilado, a não ser que já esteja em texto no pacote.", "Saves the text (Ctrl+S). A script goes in compiled, unless it is already text in the package.") } else { tr("Ligue o Modo de edição", "Turn on Edit mode") };
                if e.locked.is_none() && ui.add_enabled(can && e.changed && self.job.is_none(), theme::primary(tr("Salvar", "Save"))).on_hover_text(tip).on_disabled_hover_text(tip).clicked() {
                    save = true;
                }
                if can && !grid {
                    let tip = tr("Sugere funções e palavras enquanto você escreve. Tab confirma, as setas escolhem, Esc fecha e Ctrl+Espaço abre a lista.", "Suggests functions and words as you type. Tab accepts, the arrows choose, Esc closes and Ctrl+Space opens the list.");
                    if ui.checkbox(&mut self.cfg.autocomplete, tr("Autocompletar", "Autocomplete")).on_hover_text(tip).changed() {
                        self.cfg.save();
                        turned = true;
                    }
                }
                if e.client().is_some() {
                    let tip = tr("Abre o script em que está a função do cursor, do mod ou do jogo. Também com F12, ou com Ctrl+clique no nome dela.", "Opens the script with the function at the cursor, from the mod or the game. Also with F12, or Ctrl+click on its name.");
                    jump = ui.button(tr("Ir para a função", "Go to function")).on_hover_text(tip).clicked();
                }
                if e.table() {
                    let tip = tr("Mostra a tabela em linhas e colunas. A barra de localizar mostra o texto.", "Shows the table in rows and columns. The find bar shows the text.");
                    if ui.checkbox(&mut self.cfg.grid, tr("Grade", "Grid")).on_hover_text(tip).changed() {
                        self.cfg.save();
                        // O cursor continua na mesma linha.
                        e.target = Some(if self.cfg.grid { e.at } else { (e.grid.line(), 1) });
                        e.focus = true;
                    }
                }
                if weapon {
                    let tip = tr("Mostra cada valor numa linha, com o nome dele. A barra de localizar mostra o texto.", "Shows each value on its own line, with its name. The find bar shows the text.");
                    if ui.checkbox(&mut self.cfg.fields, tr("Campos", "Fields")).on_hover_text(tip).changed() {
                        self.cfg.save();
                    }
                }
                let (line, column) = e.at;
                if !grid {
                    ui.label(muted(&t!("Lin {line}, Col {column}", "Ln {line}, Col {column}")).small());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if e.locked.is_some() {
                        ui.label(muted(tr("só leitura", "read-only")));
                    } else if e.unsaved() {
                        ui.label(RichText::new(tr("● não salvo", "● not saved")).color(p.accent));
                    }
                    let place = match e.entry.as_deref().map(|p| p.rsplit_once('/').map_or("", |x| x.0)) {
                        Some("") => file_name(&e.file),
                        Some(dir) => format!("{} › {}", file_name(&e.file), dir.replace('/', " › ")),
                        None => e.file.parent().map(|d| d.display().to_string()).unwrap_or_default(),
                    };
                    ui.add(egui::Label::new(muted(&place)).truncate()).on_hover_text(e.file.display().to_string());
                });
            });
        });
        if let Some(why) = &e.locked {
            ui.add(egui::Label::new(muted(why)).wrap());
        }
        if let Some(why) = &e.error {
            egui::ScrollArea::vertical().id_salt("erro").max_height(54.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(why).color(p.danger)).wrap().selectable(true)));
        }
        let marks = self.find_bar(ui, e, can);
        // A caixa ou a busca podem ter mudado neste quadro.
        if e.table() && self.cfg.grid && !self.tabs.find.open {
            let free = self.dialog.is_none() && self.job.is_none();
            let to = e.target.take().map(|t| t.0).or_else(|| e.select.take().map(|s| e.text.chars().take(s.0).filter(|&c| c == '\n').count() + 1));
            if let Some(line) = to {
                e.grid.go_to(&e.text, line);
            }
            if std::mem::take(&mut e.focus) {
                e.grid.focus();
            }
            let mut text = std::mem::take(&mut e.text);
            let changed = e.grid.show(ui, e.id.with("grade"), &mut text, can, free);
            e.text = text;
            if changed {
                e.changed = e.text != e.saved;
                e.error = None;
            }
            return [save, turned, false];
        }
        if weapon && self.cfg.fields && !self.tabs.find.open {
            (e.target, e.select, e.focus) = (None, None, false);
            let mut text = std::mem::take(&mut e.text);
            let changed = e.fields.show(ui, e.id.with("grade"), &mut text, &e.saved, can && self.dialog.is_none() && self.job.is_none());
            e.text = text;
            if changed {
                e.changed = e.text != e.saved;
                e.error = None;
            }
            return [save, turned, false];
        }
        let nothing = Own::default();
        let own = self.tabs.scripts.iter().find(|s| e.client() == Some(s.client) && e.home() == s.home).map_or(&nothing, |s| &s.own);
        jump |= text_area(ui, e, can, self.dialog.is_none() && self.job.is_none(), self.cfg.autocomplete.then_some(own), &marks);
        [save, turned, jump]
    }
}

/// O texto, com os números das linhas ao lado. Sem `own`, o preenchimento automático está desligado. `marks` são os
/// trechos que a barra de localizar achou. Devolve se a pessoa quer ir até a função que está no cursor.
fn text_area(ui: &mut egui::Ui, e: &mut Editor, can: bool, free: bool, own: Option<&Own>, marks: &[(usize, usize)]) -> bool {
    let p = theme::now();
    let font = FontId::monospace(13.0);
    let lang = Lang::of(&e.path(), &e.text);
    let mut layout = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
        let key = (text.as_str(), lang, p.bg.to_array());
        let job = ui.memory_mut(|m| m.caches.cache::<egui::cache::FrameCache<LayoutJob, Colors>>().get(key).clone());
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let galley = layout(ui, &e.text.as_str(), 0.0);
    let digit = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
    let digits = galley.rows.len().max(100).ilog10() as f32 + 1.0;
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, egui::Sense::hover());
    let (left, right) = area.split_left_right_at_x(area.left() + digits * digit + 18.0);
    ui.painter().rect_filled(area, 6.0, p.bg);
    // A janela de progresso, que some neste quadro, ainda pode tirar o cursor do texto.
    if e.focus && free {
        e.focus = !ui.memory(|m| m.has_focus(e.id));
        ui.memory_mut(|m| m.request_focus(e.id));
        ui.ctx().request_repaint();
    }
    let mut go = None;
    if let Some((from, to)) = e.select.take().or_else(|| e.target.take().map(|to| [index(&e.text, to); 2].into())) {
        let cursor = CCursor::new(from);
        let mut state = egui::TextEdit::load_state(ui.ctx(), e.id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(cursor, CCursor::new(to))));
        egui::TextEdit::store_state(ui.ctx(), e.id, state);
        go = Some(cursor);
    }
    let own = own.filter(|_| can && free);
    let keys = if own.is_some() && ui.memory(|m| m.has_focus(e.id)) { ListKeys::take(ui, e.list.is_some()) } else { ListKeys::default() };
    let list_id = e.id.with("sugestoes");
    // Clicar numa sugestão não tira o cursor do texto.
    let surrender = ui.ctx().options(|o| o.input_options.surrender_focus_on);
    let over = e.list.is_some() && ui.ctx().pointer_interact_pos().and_then(|p| ui.ctx().layer_id_at(p)) == Some(egui::LayerId::new(egui::Order::Foreground, list_id));
    if over {
        ui.ctx().options_mut(|o| o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never);
    }
    let filter = |list: bool| egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: list };
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Min)));
    let shown = egui::ScrollArea::both().id_salt(e.id).auto_shrink(false).show(&mut inner, |ui| {
        let view = ui.available_size();
        ui.set_min_width(view.x.max(galley.size().x + 24.0));
        let before = if can { tr("Escreva o conteúdo aqui e aperte Ctrl+S.", "Write the content here and press Ctrl+S.") } else { "" };
        let mut fixed = e.text.as_str();
        let text: &mut dyn egui::TextBuffer = if can { &mut e.text } else { &mut fixed };
        let edit = egui::TextEdit::multiline(text)
            .id(e.id)
            .code_editor()
            .event_filter(filter(e.list.is_some()))
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(4, 4)))
            .desired_width(f32::INFINITY)
            .min_size(vec2(0.0, view.y))
            .hint_text(before)
            .layouter(&mut layout);
        let shown = edit.show(ui);
        if let Some(c) = go {
            let place = shown.galley.pos_from_cursor(c).translate(shown.galley_pos.to_vec2());
            ui.scroll_to_rect(place.expand2(vec2(60.0, 60.0)), None);
        }
        shown
    });
    ui.ctx().options_mut(|o| o.input_options.surrender_focus_on = surrender);
    let shown = shown.inner;
    let changed = shown.response.response.changed();
    if changed {
        e.changed = e.text != e.saved;
        e.error = None;
    }
    let cursor = shown.state.cursor.char_range().filter(|c| c.is_empty() && shown.response.response.has_focus()).map(|c| c.primary.index.0);
    let clicked = e.suggest(own.zip(cursor), changed, &keys).then(|| {
        ui.memory_mut(|m| m.set_focus_lock_filter(e.id, filter(true)));
        let l = e.list.as_mut()?;
        let word = shown.galley.pos_from_cursor(CCursor::new(l.from)).translate(shown.galley_pos.to_vec2());
        l.show(ui.ctx(), list_id, word)
    });
    if let Some(i) = clicked.flatten().or(keys.accept.then_some(usize::MAX)) {
        e.accept(ui.ctx(), i);
        ui.ctx().request_repaint();
    }
    if let Some(c) = shown.state.cursor.char_range() {
        let at = shown.galley.layout_from_cursor(c.primary);
        e.at = (at.row + 1, at.column.0 + 1);
    }
    let rows = &shown.galley.rows;
    let from = rows.partition_point(|r| shown.galley_pos.y + r.rect().bottom() < left.top());
    if !marks.is_empty() {
        let (painter, now) = (ui.painter_at(right), e.chosen(ui.ctx()));
        let mut start: usize = rows[..from].iter().map(|r| r.char_count_including_newline().0).sum();
        for r in &rows[from..] {
            let origin = shown.galley_pos + r.pos.to_vec2();
            if origin.y > right.bottom() {
                break;
            }
            let end = start + r.char_count_including_newline().0;
            for &(a, b) in marks[marks.partition_point(|m| m.1 <= start)..].iter().take_while(|m| m.0 < end) {
                let x = |at: usize| origin.x + r.x_offset(egui::text::CharIndex(at.clamp(start, end) - start));
                let rect = egui::Rect::from_x_y_ranges(x(a)..=x(b), origin.y..=origin.y + r.rect().height());
                painter.rect_filled(rect, 2.0, p.amber.gamma_multiply(0.22));
                if now == Some((a, b)) {
                    painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.5, p.amber), egui::StrokeKind::Outside);
                }
            }
            start = end;
        }
    }
    let painter = ui.painter_at(left);
    for (i, r) in rows.iter().enumerate().skip(from) {
        let y = shown.galley_pos.y + r.pos.y;
        if y > left.bottom() {
            break;
        }
        let color = if i + 1 == e.at.0 { p.text } else { p.muted.gamma_multiply(0.7) };
        painter.text(egui::pos2(left.right() - 6.0, y), egui::Align2::RIGHT_TOP, i + 1, font.clone(), color);
    }
    e.client().is_some() && jump::asked(ui, &shown.response.response)
}

// ---- preenchimento automático ----

/// As teclas que valem para a lista, e não para o texto, enquanto ela está aberta.
#[derive(Default)]
struct ListKeys {
    down: isize,
    accept: bool,
    dismiss: bool,
    /// Ctrl+Espaço.
    ask: bool,
    /// Uma letra foi digitada, e não colada ou apagada.
    typed: bool,
}

impl ListKeys {
    fn take(ui: &egui::Ui, open: bool) -> Self {
        use egui::{Event, Key};
        let mut k = Self::default();
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Text(t) => {
                    k.typed |= t.chars().count() == 1;
                    true
                }
                Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() && open => {
                    match key {
                        Key::ArrowDown => k.down += 1,
                        Key::ArrowUp => k.down -= 1,
                        Key::PageDown => k.down += Suggestions::ROWS as isize,
                        Key::PageUp => k.down -= Suggestions::ROWS as isize,
                        Key::Tab => k.accept = true,
                        Key::Escape => k.dismiss = true,
                        _ => return true,
                    }
                    false
                }
                Event::Key { key: Key::Space, pressed: true, modifiers, .. } if modifiers.command && !modifiers.alt => {
                    k.ask = true;
                    false
                }
                _ => true,
            });
        });
        k
    }
}

impl Editor {
    /// Acompanha o que foi escrito e devolve se a lista está aberta. `cursor` traz as funções dos outros scripts e a posição
    /// dele, em letras.
    fn suggest(&mut self, cursor: Option<(&Own, usize)>, changed: bool, keys: &ListKeys) -> bool {
        let Some((own, at)) = cursor.filter(|_| !keys.dismiss && self.text.len() <= COLORED) else {
            self.list = None;
            return false;
        };
        if keys.ask || changed && (keys.typed || self.list.is_some()) {
            let end = self.text.char_indices().nth(at).map_or(self.text.len(), |x| x.0);
            let path = self.path();
            let place = suggest::Place { path: &path, game: self.game, own };
            self.list = suggest::find(&self.text, end, &place, keys.ask).map(|f| {
                let from = at - self.text[f.start..end].chars().count();
                Suggestions { from, to: at, items: f.items, chosen: 0, follow: true }
            });
        } else if changed || self.list.as_ref().is_some_and(|l| l.to != at) {
            self.list = None;
        }
        let Some(l) = &mut self.list else { return false };
        if keys.down != 0 {
            let last = l.items.len() as isize - 1;
            // As setas dão a volta; as páginas param na ponta.
            let to = l.chosen as isize + keys.down;
            l.chosen = if keys.down.abs() == 1 { to.rem_euclid(last + 1) } else { to.clamp(0, last) } as usize;
            l.follow = true;
        }
        true
    }

    /// Troca a palavra pela sugestão `i`, ou pela escolhida se `i` passar do fim.
    fn accept(&mut self, ctx: &egui::Context, i: usize) {
        let Some(mut l) = self.list.take() else { return };
        // Ctrl+Z volta ao que estava escrito antes da sugestão.
        if let Some(mut state) = egui::TextEdit::load_state(ctx, self.id) {
            let mut undoer = state.undoer();
            undoer.add_undo(&(CCursorRange::one(CCursor::new(l.to)), self.text.clone()));
            state.set_undoer(undoer);
            egui::TextEdit::store_state(ctx, self.id, state);
        }
        let item = l.items.swap_remove(if i < l.items.len() { i } else { l.chosen });
        let byte = |at: usize| self.text.char_indices().nth(at).map_or(self.text.len(), |x| x.0);
        let (from, to) = (byte(l.from), byte(l.to));
        self.text.replace_range(from..to, &item.insert);
        self.changed = self.text != self.saved;
        self.error = None;
        let before: String = self.text.chars().take(l.from + item.caret).collect();
        let line = before.matches('\n').count() + 1;
        self.target = Some((line, before.rsplit('\n').next().unwrap_or_default().chars().count() + 1));
    }
}

impl Suggestions {
    const ROWS: usize = 9;

    /// Desenha a lista junto da palavra. Devolve a sugestão em que a pessoa clicou.
    fn show(&mut self, ctx: &egui::Context, id: egui::Id, word: egui::Rect) -> Option<usize> {
        const ROW: f32 = 22.0;
        let p = theme::now();
        let screen = ctx.content_rect();
        let width = 520.0_f32.min(screen.width() - 40.0);
        let height = self.items.len().min(Self::ROWS) as f32 * ROW;
        let full = height + 34.0;
        // Embaixo da palavra, ou em cima se não couber.
        let y = if word.bottom() + full < screen.bottom() { word.bottom() + 3.0 } else { word.top() - full - 3.0 };
        let mono = FontId::monospace(13.0);
        let mut clicked = None;
        let frame = |ui: &egui::Ui| egui::Frame::popup(ui.style()).inner_margin(4.0).corner_radius(6.0);
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(egui::pos2(word.left() - 34.0, y)).constrain_to(screen.shrink(4.0)).show(ctx, |ui| {
            frame(ui).show(ui, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, item) in self.items.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), egui::Sense::click());
                        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == self.chosen, &item.label));
                        if i == self.chosen && self.follow {
                            ui.scroll_to_rect(rect, None);
                        }
                        if r.clicked() {
                            clicked = Some(i);
                        }
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let fill = if i == self.chosen { p.select } else if r.hovered() { p.hover } else { Color32::TRANSPARENT };
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        painter.rect_filled(rect, 4.0, fill);
                        let (mark, color) = item.what.mark();
                        let mid = rect.center().y;
                        // A letra do código fica um pouco mais alta que a outra.
                        painter.text(egui::pos2(rect.left() + 14.0, mid + 1.5), egui::Align2::CENTER_CENTER, mark, mono.clone(), color);
                        let name = painter.text(egui::pos2(rect.left() + 30.0, mid + 1.5), egui::Align2::LEFT_CENTER, &item.label, mono.clone(), p.text);
                        let detail = painter.layout_no_wrap(item.detail.clone(), FontId::proportional(12.0), p.muted);
                        // O que não couber é cortado do lado dos parâmetros, e não do nome.
                        let left = (rect.right() - 8.0 - detail.size().x).max(name.right() + 14.0);
                        painter.galley(egui::pos2(left, mid - detail.size().y / 2.0), detail, p.muted);
                    }
                });
                ui.add_space(5.0);
                ui.label(RichText::new(tr("Tab confirma · ↑ ↓ escolhem · Esc fecha", "Tab accepts · ↑ ↓ choose · Esc closes")).small().color(p.muted));
            });
        });
        self.follow = false;
        clicked
    }
}

// ---- cores ----

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Lang {
    Script,
    Json,
    /// Comentários com barras, textos entre aspas e números.
    Config,
    Plain,
}

impl Lang {
    fn of(path: &str, text: &str) -> Self {
        if text.len() > COLORED {
            return Self::Plain;
        }
        match extension(path).as_str() {
            "gsc" | "csc" | "lua" => Self::Script,
            "json" => Self::Json,
            "txt" | "csv" | "xml" | "ini" | "" => Self::Plain,
            _ => Self::Config,
        }
    }
}

const WORDS: [&str; 34] = [
    "if", "else", "while", "for", "foreach", "in", "do", "switch", "case", "default", "break", "continue", "return", "wait", "waittill", "waittillmatch", "waittillframeend", "notify", "endon", "thread", "childthread", "self", "level", "game",
    "anim", "true", "false", "undefined", "function", "local", "end", "then", "nil", "size",
];

/// Um lugar para guardar o texto colorido de um quadro para o outro.
#[derive(Default)]
struct Colors;

impl egui::cache::ComputerMut<(&str, Lang, [u8; 4]), LayoutJob> for Colors {
    fn compute(&mut self, (text, lang, _): (&str, Lang, [u8; 4])) -> LayoutJob {
        paint(text, lang)
    }
}

fn paint(text: &str, lang: Lang) -> LayoutJob {
    let p = theme::now();
    let mut job = LayoutJob { wrap: egui::text::TextWrapping { max_width: f32::INFINITY, ..Default::default() }, keep_trailing_whitespace: true, ..Default::default() };
    let mut put = |from: usize, to: usize, color: Color32| {
        if from < to {
            job.append(&text[from..to], 0.0, TextFormat::simple(FontId::monospace(13.0), color));
        }
    };
    let b = text.as_bytes();
    let find = |from: usize, what: &str| text[from..].find(what).map(|i| from + i);
    let is_word = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    // `plain` é onde começa o trecho sem cor que ainda não foi posto.
    let (mut i, mut plain) = (0, 0);
    while i < b.len() && lang != Lang::Plain {
        let from = i;
        let next = b.get(i + 1).copied().unwrap_or_default();
        let color = match b[i] {
            b'/' if next == b'/' && lang != Lang::Json => {
                i = find(i, "\n").unwrap_or(b.len());
                Some(p.muted)
            }
            b'/' if next == b'*' && lang != Lang::Json => {
                i = find(i + 2, "*/").map_or(b.len(), |x| x + 2);
                Some(p.muted)
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                    i += if b[i] == b'\\' && i + 1 < b.len() && b[i + 1].is_ascii() && b[i + 1] != b'\n' { 2 } else { 1 };
                }
                i = (i + usize::from(b.get(i) == Some(&b'"'))).min(b.len());
                let key = lang == Lang::Json && text[i..].trim_start().starts_with(':');
                Some(if key { p.cyan } else { p.green })
            }
            b'#' if lang == Lang::Script && next.is_ascii_alphabetic() => {
                i += 1;
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                Some(p.pink)
            }
            c if c.is_ascii_digit() => {
                while i < b.len() && (is_word(b[i]) || b[i] == b'.') {
                    i += 1;
                }
                Some(p.amber)
            }
            c if is_word(c) => {
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                let word = &text[from..i];
                let call = lang == Lang::Script && text[i..].trim_start_matches(' ').starts_with('(');
                match lang {
                    Lang::Script | Lang::Json if WORDS.contains(&word) || word == "null" => Some(p.pink),
                    _ => call.then_some(p.cyan),
                }
            }
            _ => {
                i += 1;
                None
            }
        };
        if let Some(c) = color {
            put(plain, from, p.text);
            put(from, i, c);
            plain = i;
        }
    }
    put(plain, b.len(), p.text);
    if text.is_empty() {
        job.append("", 0.0, TextFormat::simple(FontId::monospace(13.0), p.text));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_o_erro_e_colore_sem_perder_letras() {
        let error = "O script maps/mp/x.gsc tem um erro e não foi compilado. maps/mp/x.gsc:4:9: unexpected token '='.";
        assert_eq!((position(error, "a.gsc"), position("Sem lugar: nenhum", "a")), (Some((4, 9)), None));
        let menu = "O FastFile não pôde ser montado.\nERROR: ui/a.menu L58:13 Expression is expected";
        assert_eq!((position(menu, "a.menu"), position(menu, "b.menu")), (Some((58, 13)), None));
        assert_eq!(position("[json.exception.parse_error.101] parse error at line 3, column 12: syntax error", "a.json"), Some((3, 12)));
        let text = "ab\nção\n\nfim";
        assert_eq!([(1, 1), (2, 3), (2, 99), (3, 1), (4, 2), (99, 1)].map(|p| index(text, p)), [0, 5, 6, 7, 9, 11]);
        let odd = "#include maps\\mp;\n// é\n/* ç\n*/ x = \"a\\\"é\\\n\"; f( 1.5, level ) \"sem fim \\";
        for lang in [Lang::Script, Lang::Json, Lang::Config, Lang::Plain] {
            for end in (0..=odd.len()).filter(|&i| odd.is_char_boundary(i)) {
                assert_eq!(paint(&odd[..end], lang).text, odd[..end]);
            }
        }
    }
}
