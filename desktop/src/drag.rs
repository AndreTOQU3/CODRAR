//! Arrastar para fora da janela e área de transferência. Os arquivos só são extraídos quando o destino os pede.
#[cfg(windows)]
mod imp {
    use crate::app::{Msg, file_name};
    use eframe::egui;
    use rustyrar_core::cod::t;
    use rustyrar_core::tools::TempDir;
    use rustyrar_core::{CancelToken, ExtractOptions, ExtractTarget, OperationSummary, ProgressEvent, ProgressTracker, RustyRarError, extract_archive};
    use std::mem::ManuallyDrop;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
    use std::time::Duration;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::*;
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::{
        CFSTR_LOGICALPERFORMEDDROPEFFECT, CFSTR_PASTESUCCEEDED, CFSTR_PERFORMEDDROPEFFECT, CFSTR_PREFERREDDROPEFFECT, DROPFILES, DragQueryFileW, HDROP, IDataObjectAsyncCapability, IDataObjectAsyncCapability_Impl, IProgressDialog, PROGDLG_NOMINIMIZE, SHCreateStdEnumFmtEtc,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowThreadProcessId, IDC_NO, LoadCursorW, SetCursor, WindowFromPoint};
    use windows::core::{AgileReference, BOOL, GUID, HRESULT, HSTRING, Interface, PCWSTR, Ref, Result, implement, w};

    #[derive(Clone)]
    pub enum Source {
        /// Arquivos que já estão no disco.
        Files(Vec<PathBuf>),
        Package {
            options: ExtractOptions,
            /// Pasta aberta no pacote; o destino recebe os itens a partir dela.
            dir: String,
            /// Nomes que os itens terão no destino.
            names: Vec<String>,
        },
    }

    struct State {
        source: Source,
        tx: Sender<Msg>,
        ctx: egui::Context,
        /// O botão foi solto sobre outro programa: hora de extrair.
        released: AtomicBool,
        /// O destino avisou que está copiando por conta própria.
        copying: AtomicBool,
        /// Na área de transferência os itens podem ser colados mais de uma vez: a pasta fica.
        clip: Option<DROPEFFECT>,
        /// Quem colou avisou que terminou.
        pasted: AtomicBool,
        done: Mutex<Option<std::result::Result<Vec<PathBuf>, ()>>>,
        temp: Mutex<Option<TempDir>>,
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Outros programas podem ler os arquivos depois de recebê-los, então as pastas ficam até o fim.
    static KEPT: Mutex<Vec<Arc<State>>> = Mutex::new(Vec::new());

    pub fn close() {
        for s in lock(&KEPT).drain(..) {
            if let Some(t) = lock(&s.temp).take() {
                // Uma cópia ainda em curso precisa da pasta. A sobra é apagada noutro dia.
                if s.copying.load(Relaxed) { std::mem::forget(t) } else { drop(t) }
            }
        }
    }

    impl State {
        fn temp_path(&self) -> PathBuf {
            lock(&self.temp).as_ref().map(|t| t.path().join("arrastar")).unwrap_or_default()
        }

        fn planned(&self) -> Vec<PathBuf> {
            match &self.source {
                Source::Files(f) => f.clone(),
                Source::Package { dir, names, .. } => names.iter().map(|n| self.temp_path().join(dir).join(n)).collect(),
            }
        }

        fn paths(&self) -> Option<Vec<PathBuf>> {
            let Source::Package { options, dir, names } = &self.source else { return Some(self.planned()) };
            if !self.released.load(Relaxed) {
                return Some(self.planned());
            }
            let mut done = lock(&self.done);
            done.get_or_insert_with(|| {
                let root = self.temp_path();
                let result = self.extract(options, &root);
                let paths = result.as_ref().map(|_| found(&root, dir, names)).map_err(|_| ());
                self.send(Msg::Dragged(result.map(|s| (s.files_processed, s.undecompiled))));
                paths
            })
            .clone()
            .ok()
        }

        fn extract(&self, options: &ExtractOptions, root: &Path) -> std::result::Result<OperationSummary, RustyRarError> {
            let title = t!("Extraindo {}", "Extracting {}", file_name(&options.archive_path));
            let progress = Arc::new(Mutex::new(None));
            let cancel = CancelToken::new();
            let ended = Arc::new(AtomicBool::new(false));
            show_progress(title.clone(), progress.clone(), cancel.clone(), ended.clone());
            let tracker = ProgressTracker::new(title, 0, 0, move |e| *lock(&progress) = Some(e));
            let r = extract_archive(&ExtractOptions { target: ExtractTarget::Custom(root.to_path_buf()), ..options.clone() }, 0, &tracker, &cancel);
            ended.store(true, Relaxed);
            r
        }

        /// O destino já tem a cópia dele: a pasta temporária pode sumir.
        fn finished(&self) {
            self.copying.store(false, Relaxed);
            if self.clip.is_some() {
                self.pasted.store(true, Relaxed);
                return self.ctx.request_repaint();
            }
            lock(&self.temp).take();
        }

        fn send(&self, m: Msg) {
            let _ = self.tx.send(m);
            self.ctx.request_repaint();
        }
    }

    const PROGRESS_DIALOG: GUID = GUID::from_u128(0xf8383852_fcd3_11d1_a6b9_006097df5bd4);

    /// Progresso numa janela do próprio Windows, porque a nossa fica parada até o destino receber os arquivos.
    fn show_progress(title: String, progress: Arc<Mutex<Option<ProgressEvent>>>, cancel: CancelToken, ended: Arc<AtomicBool>) {
        std::thread::spawn(move || {
            // Extrações curtas nem chegam a mostrar a janela.
            for _ in 0..7 {
                std::thread::sleep(Duration::from_millis(100));
                if ended.load(Relaxed) {
                    return;
                }
            }
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let Ok(d) = CoCreateInstance::<_, IProgressDialog>(&PROGRESS_DIALOG, None, CLSCTX_INPROC_SERVER) else { return };
                let _ = d.SetTitle(w!("CODRAR"));
                let _ = d.SetLine(1, &HSTRING::from(title), false, None);
                let _ = d.StartProgressDialog(None, None, PROGDLG_NOMINIMIZE, None);
                while !ended.load(Relaxed) {
                    if d.HasUserCancelled().as_bool() {
                        cancel.cancel();
                    }
                    if let Some(e) = lock(&progress).clone() {
                        let _ = d.SetProgress64((e.percent * 10.0) as u64, 1000);
                        let _ = d.SetLine(2, &HSTRING::from(e.current_file), true, None);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let _ = d.StopProgressDialog();
            }
        });
    }

    /// O que entregar: os itens da pasta aberta ou, numa lista filtrada, cada arquivo.
    pub fn found(root: &Path, dir: &str, names: &[String]) -> Vec<PathBuf> {
        let base = root.join(dir);
        let nested = names.iter().any(|n| n.contains('/'));
        if let (false, Ok(items)) = (nested, std::fs::read_dir(&base)) {
            return items.flatten().map(|e| e.path()).collect();
        }
        files(root)
    }

    pub fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) { out.extend(files(&e.path())) } else { out.push(e.path()) }
        }
        out
    }

    fn format() -> FORMATETC {
        global(CF_HDROP.0)
    }

    fn named(name: PCWSTR) -> u16 {
        unsafe { RegisterClipboardFormatW(name) as u16 }
    }

    fn global(format: u16) -> FORMATETC {
        FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
    }

    /// Copia bytes para um bloco de memória que outro programa pode receber.
    fn block(data: &[u8]) -> Result<STGMEDIUM> {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, data.len())?;
            let p = GlobalLock(h).cast::<u8>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = GlobalUnlock(h);
            Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: h }, pUnkForRelease: ManuallyDrop::new(None) })
        }
    }

    fn hdrop(paths: &[PathBuf]) -> Result<STGMEDIUM> {
        use std::os::windows::ffi::OsStrExt;
        let mut text: Vec<u16> = paths.iter().flat_map(|p| p.as_os_str().encode_wide().map(|c| if c == u16::from(b'/') { u16::from(b'\\') } else { c }).chain([0])).collect();
        text.push(0);
        let mut data = vec![0u8; size_of::<DROPFILES>()];
        let head = DROPFILES { pFiles: data.len() as u32, fWide: true.into(), ..Default::default() };
        unsafe { data.as_mut_ptr().cast::<DROPFILES>().write_unaligned(head) };
        data.extend(text.iter().flat_map(|c| c.to_le_bytes()));
        block(&data)
    }

    // Fora da linha da interface: a janela continua viva enquanto o Explorer espera a extração.
    #[implement(IDataObject, IDataObjectAsyncCapability, Agile = false)]
    struct Data(Arc<State>);

    impl IDataObject_Impl for Data_Impl {
        fn GetData(&self, f: *const FORMATETC) -> Result<STGMEDIUM> {
            self.QueryGetData(f).ok()?;
            if let (Some(effect), false) = (self.0.clip, unsafe { (*f).cfFormat } == CF_HDROP.0) {
                return block(&effect.0.to_le_bytes());
            }
            hdrop(&self.0.paths().ok_or(E_ABORT)?)
        }
        fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn QueryGetData(&self, f: *const FORMATETC) -> HRESULT {
            let Some(f) = (unsafe { f.as_ref() }) else { return E_POINTER };
            let known = f.cfFormat == CF_HDROP.0 || self.0.clip.is_some() && f.cfFormat == named(CFSTR_PREFERREDDROPEFFECT);
            let ours = known && f.dwAspect == DVASPECT_CONTENT.0 && f.tymed & TYMED_HGLOBAL.0 as u32 != 0;
            if ours { S_OK } else { DV_E_FORMATETC }
        }
        fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
            if let Some(o) = unsafe { out.as_mut() } {
                o.ptd = std::ptr::null_mut();
            }
            E_NOTIMPL
        }
        fn SetData(&self, f: *const FORMATETC, medium: *const STGMEDIUM, release: BOOL) -> Result<()> {
            // O Explorer nem sempre chama EndOperation, mas avisa por aqui que terminou de copiar.
            let format = unsafe { f.as_ref() }.map_or(0, |f| f.cfFormat);
            let pasted = self.0.clip.is_some() && [CFSTR_PASTESUCCEEDED, CFSTR_LOGICALPERFORMEDDROPEFFECT].into_iter().any(|n| named(n) == format);
            if !self.0.released.load(Relaxed) || !(pasted || format == named(CFSTR_PERFORMEDDROPEFFECT)) {
                return Err(E_NOTIMPL.into());
            }
            self.0.finished();
            if release.as_bool() {
                unsafe { ReleaseStgMedium(medium.cast_mut()) };
            }
            Ok(())
        }
        fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
            if direction != DATADIR_GET.0 as u32 {
                return Err(E_NOTIMPL.into());
            }
            let all = [format(), global(named(CFSTR_PREFERREDDROPEFFECT))];
            unsafe { SHCreateStdEnumFmtEtc(if self.0.clip.is_some() { &all } else { &all[..1] }) }
        }
        fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }
        fn DUnadvise(&self, _: u32) -> Result<()> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }
        fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
            Err(OLE_E_ADVISENOTSUPPORTED.into())
        }
    }

    impl IDataObjectAsyncCapability_Impl for Data_Impl {
        fn SetAsyncMode(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
        fn GetAsyncMode(&self) -> Result<BOOL> {
            Ok(true.into())
        }
        fn StartOperation(&self, _: Ref<IBindCtx>) -> Result<()> {
            self.0.copying.store(true, Relaxed);
            Ok(())
        }
        fn InOperation(&self) -> Result<BOOL> {
            Ok(self.0.copying.load(Relaxed).into())
        }
        fn EndOperation(&self, _: HRESULT, _: Ref<IBindCtx>, _: u32) -> Result<()> {
            self.0.finished();
            Ok(())
        }
    }

    #[implement(IDropSource)]
    struct Origin(Arc<State>);

    fn over_own_window() -> bool {
        unsafe {
            let (mut at, mut pid) = (POINT::default(), 0);
            let _ = GetCursorPos(&mut at);
            GetWindowThreadProcessId(WindowFromPoint(at), Some(&mut pid));
            pid == std::process::id()
        }
    }

    impl IDropSource_Impl for Origin_Impl {
        fn QueryContinueDrag(&self, esc: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
            if esc.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            if keys.contains(MK_LBUTTON) {
                return S_OK;
            }
            if over_own_window() {
                return DRAGDROP_S_CANCEL;
            }
            self.0.released.store(true, Relaxed);
            DRAGDROP_S_DROP
        }
        fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
            if over_own_window() {
                unsafe { SetCursor(LoadCursorW(None, IDC_NO).ok()) };
                return S_OK;
            }
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    /// Cria o objeto numa linha própria, onde o COM atende as chamadas dos outros programas.
    fn data_object(state: Arc<State>) -> Result<IDataObject> {
        type Order = (Arc<State>, Sender<Result<AgileReference<IDataObject>>>);
        static HOST: OnceLock<Mutex<Sender<Order>>> = OnceLock::new();
        let host = HOST.get_or_init(|| {
            let (tx, orders) = channel::<Order>();
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                while let Ok((state, reply)) = orders.recv() {
                    let data: IDataObject = Data(state).into();
                    let _ = reply.send(AgileReference::new(&data));
                }
            });
            Mutex::new(tx)
        });
        let (tx, rx) = channel();
        let _ = lock(host).send((state, tx));
        rx.recv().map_err(|_| E_FAIL)??.resolve()
    }

    fn state(source: Source, clip: Option<DROPEFFECT>, tx: Sender<Msg>, ctx: egui::Context) -> std::result::Result<Arc<State>, String> {
        let temp = match source {
            Source::Files(_) => None,
            Source::Package { .. } => Some(TempDir::new().map_err(|e| e.to_string())?),
        };
        Ok(Arc::new(State {
            source,
            tx,
            ctx,
            released: clip.is_some().into(),
            copying: false.into(),
            clip,
            pasted: false.into(),
            done: Mutex::new(None),
            temp: Mutex::new(temp),
        }))
    }

    /// Só volta quando a pessoa solta o botão ou desiste.
    pub fn run(source: Source, tx: Sender<Msg>, ctx: egui::Context) -> std::result::Result<(), String> {
        let state = state(source, None, tx, ctx)?;
        let data = data_object(state.clone()).map_err(|e| e.message())?;
        let origin: IDropSource = Origin(state.clone()).into();
        let mut effect = DROPEFFECT_NONE;
        let r = unsafe {
            let _ = OleInitialize(None);
            DoDragDrop(&data, &origin, DROPEFFECT_COPY, &mut effect)
        };
        if r == DRAGDROP_S_DROP && (state.copying.load(Relaxed) || lock(&state.done).is_some()) {
            lock(&KEPT).push(state);
        } else {
            lock(&state.temp).take();
        }
        if r.is_err() { Err(r.message()) } else { Ok(()) }
    }

    /// Itens que este programa pôs na área de transferência.
    pub struct Clip {
        data: IDataObject,
        state: Arc<State>,
    }

    fn set_clipboard(data: Option<&IDataObject>) -> Result<()> {
        // Outro programa pode estar com ela aberta por um instante.
        let mut r = Ok(());
        for _ in 0..20 {
            r = unsafe { OleSetClipboard(data) };
            if r.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        r
    }

    impl Clip {
        pub fn new(source: Source, cut: bool, tx: Sender<Msg>, ctx: egui::Context) -> std::result::Result<Self, String> {
            let state = state(source, Some(if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY }), tx, ctx)?;
            let data = data_object(state.clone()).map_err(|e| e.message())?;
            let _ = unsafe { OleInitialize(None) };
            set_clipboard(Some(&data)).map_err(|e| e.message())?;
            Ok(Self { data, state })
        }

        /// Nada foi copiado depois, nem aqui nem em outro programa.
        pub fn current(&self) -> bool {
            windows_core::link!("ole32.dll" "system" fn OleIsCurrentClipboard(data: *mut std::ffi::c_void) -> HRESULT);
            unsafe { OleIsCurrentClipboard(self.data.as_raw()) == S_OK }
        }

        /// Outro programa colou os itens recortados e levou todos os arquivos.
        pub fn taken(&self) -> bool {
            let s = &self.state;
            if !s.pasted.load(Relaxed) || s.copying.load(Relaxed) {
                return false;
            }
            let extracted = s.done.try_lock().is_ok_and(|d| matches!(&*d, Some(Ok(p)) if !p.is_empty()));
            extracted && files(&s.temp_path()).is_empty()
        }

        /// Os itens já foram para outro lugar: colar de novo não faz sentido.
        pub fn clear(&self) {
            if self.current() {
                let _ = set_clipboard(None);
            }
        }

        /// O programa vai fechar. Arquivos do disco continuam disponíveis para colar.
        pub fn leave(&self) {
            match self.state.source {
                Source::Files(_) if self.current() => drop(unsafe { OleFlushClipboard() }),
                _ => self.clear(),
            }
        }
    }

    impl Drop for Clip {
        fn drop(&mut self) {
            if self.state.copying.load(Relaxed) {
                lock(&KEPT).push(self.state.clone());
            } else {
                lock(&self.state.temp).take();
            }
        }
    }

    fn read(format: u16) -> Option<Vec<u8>> {
        unsafe {
            let _ = OleInitialize(None);
            let mut medium = OleGetClipboard().ok()?.GetData(&global(format)).ok()?;
            let h = medium.u.hGlobal;
            let p = GlobalLock(h).cast::<u8>();
            let data = (!p.is_null()).then(|| std::slice::from_raw_parts(p, GlobalSize(h)).to_vec());
            let _ = GlobalUnlock(h);
            ReleaseStgMedium(&mut medium);
            data
        }
    }

    /// Num teclado brasileiro, a janela não fica sabendo do Alt da direita (AltGr).
    pub fn right_alt() -> bool {
        windows::core::link!("user32.dll" "system" fn GetKeyState(key: i32) -> i16);
        const VK_RMENU: i32 = 0xa5;
        unsafe { GetKeyState(VK_RMENU) < 0 }
    }

    pub fn has_files() -> bool {
        unsafe { IsClipboardFormatAvailable(CF_HDROP.0.into()).is_ok() }
    }

    /// Muda cada vez que alguém copia alguma coisa.
    pub fn serial() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn clear() {
        let _ = set_clipboard(None);
    }

    /// Arquivos copiados em outro programa, e se foram recortados.
    pub fn clipboard_files() -> Option<(Vec<PathBuf>, bool)> {
        use std::os::windows::ffi::OsStringExt;
        let mut paths = Vec::new();
        unsafe {
            let _ = OleInitialize(None);
            let mut medium = OleGetClipboard().ok()?.GetData(&format()).ok()?;
            let h = HDROP(medium.u.hGlobal.0);
            for i in 0..DragQueryFileW(h, u32::MAX, None) {
                let mut name = vec![0; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut name)) as usize;
                paths.push(PathBuf::from(std::ffi::OsString::from_wide(&name[..n])));
            }
            ReleaseStgMedium(&mut medium);
        }
        let effect = read(named(CFSTR_PREFERREDDROPEFFECT)).and_then(|d| Some(u32::from_le_bytes(*d.first_chunk()?))).unwrap_or(1);
        (!paths.is_empty()).then_some((paths, effect & DROPEFFECT_MOVE.0 != 0 && effect & DROPEFFECT_COPY.0 == 0))
    }

    /// Põe um texto na área de transferência, com as quebras de linha do Windows.
    pub fn copy_text(text: &str) -> std::result::Result<(), String> {
        windows_core::link!("user32.dll" "system" fn GetActiveWindow() -> HWND);
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let data: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let put = || -> Result<()> {
            unsafe {
                let mut medium = block(&data)?;
                // Outro programa pode estar com ela aberta por um instante.
                let owner = Some(GetActiveWindow()).filter(|w| !w.is_invalid());
                let mut open = Ok(());
                for _ in 0..20 {
                    open = OpenClipboard(owner);
                    if open.is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                let done = open.and_then(|()| {
                    let set = EmptyClipboard().and_then(|()| SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(medium.u.hGlobal.0))));
                    let _ = CloseClipboard();
                    set
                });
                // Deu certo: a memória agora é do Windows.
                if done.is_err() {
                    ReleaseStgMedium(&mut medium);
                }
                done.map(|_| ())
            }
        };
        put().map_err(|e| e.message())
    }

    pub fn clipboard_text() -> Option<String> {
        let data = read(CF_UNICODETEXT.0)?;
        let text: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        Some(String::from_utf16_lossy(&text).replace("\r\n", "\n"))
    }

    #[cfg(test)]
    pub mod tests {
        use super::*;
        use std::ffi::c_void;
        use windows::Win32::UI::Shell::{BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, IShellItem, SHCreateItemFromParsingName};
        use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};
        use windows::core::{HSTRING, PCSTR};

        /// Uma estação de janelas só dos testes: a área de transferência de quem os roda fica como está.
        /// Ela é uma para todos, então cada teste espera a vez.
        pub fn isolate() -> MutexGuard<'static, ()> {
            static ONE: Mutex<()> = Mutex::new(());
            let guard = lock(&ONE);
            windows_core::link!("user32.dll" "system" fn CreateWindowStationW(name: PCWSTR, flags: u32, access: u32, security: *const c_void) -> isize);
            windows_core::link!("user32.dll" "system" fn SetProcessWindowStation(station: isize) -> i32);
            windows_core::link!("user32.dll" "system" fn CreateDesktopW(name: PCWSTR, device: *const c_void, mode: *const c_void, flags: u32, access: u32, security: *const c_void) -> isize);
            windows_core::link!("user32.dll" "system" fn SetThreadDesktop(desktop: isize) -> i32);
            static DESKTOP: OnceLock<isize> = OnceLock::new();
            const ALL: u32 = 0x1000_0000;
            unsafe {
                let desktop = *DESKTOP.get_or_init(|| {
                    let name = HSTRING::from(format!("codrar-teste-{}", std::process::id()));
                    let station = CreateWindowStationW(PCWSTR(name.as_ptr()), 0, ALL, std::ptr::null());
                    assert!(station != 0 && SetProcessWindowStation(station) != 0);
                    CreateDesktopW(PCWSTR(name.as_ptr()), std::ptr::null(), std::ptr::null(), 0, ALL, std::ptr::null())
                });
                assert!(desktop != 0 && SetThreadDesktop(desktop) != 0);
                OleInitialize(None).unwrap();
            }
            guard
        }

        /// O comando Colar do Explorer numa pasta.
        pub fn shell_paste(folder: &Path) {
            unsafe {
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None).unwrap();
                let menu: IContextMenu = item.BindToHandler(None, &BHID_SFUIObject).unwrap();
                let h = CreatePopupMenu().unwrap();
                menu.QueryContextMenu(h, 0, 1, 0x7fff, CMF_NORMAL).ok().unwrap();
                // Sem perguntas nem janelas: ninguém veria as desta estação.
                let info = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, fMask: 0x400, lpVerb: PCSTR(c"paste".as_ptr().cast()), nShow: 1, ..Default::default() };
                menu.InvokeCommand(&info).unwrap();
                let _ = DestroyMenu(h);
            }
        }

        pub fn pump() {
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
            }
        }

        fn wait(what: &str, ready: impl Fn() -> bool) {
            let start = std::time::Instant::now();
            while !ready() {
                assert!(start.elapsed().as_secs() < 20, "demorou: {what}");
                pump();
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Solta os itens numa pasta de verdade, com o mesmo código que o Explorer usa.
        #[test]
        fn soltar_numa_pasta_extrai_so_os_itens_escolhidos() {
            let _alone = isolate();
            let base = std::env::temp_dir().join(format!("codrar-soltar-{}", std::process::id()));
            for (f, text) in [("p/a/b/um.txt", "1"), ("p/a/b/sub/dois.txt", "22"), ("p/a/fora.txt", "333")] {
                std::fs::create_dir_all(base.join(f).parent().unwrap()).unwrap();
                std::fs::write(base.join(f), text).unwrap();
            }
            // DDS de 1 x 1 em BGRA, para conferir o nome novo depois da conversão.
            let mut dds = vec![0u8; 132];
            for (at, v) in [(0, 0x2053_4444_u32), (4, 124), (8, 0x100f), (12, 1), (16, 1), (76, 32), (80, 0x41), (88, 32), (92, 0xff_0000), (96, 0xff00), (100, 0xff), (104, 0xff00_0000), (108, 0x1000), (128, 0xffff_ffff)] {
                dds[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
            std::fs::write(base.join("p/a/b/sub/foto.dds"), dds).unwrap();
            let zip = base.join("teste.zip");
            let create = rustyrar_core::CreateOptions {
                inputs: vec![base.join("p")],
                output_path: zip.clone(),
                format: rustyrar_core::ArchiveFormat::Zip,
                level: rustyrar_core::CompressionLevel::Fast,
                password: None,
                threads: 0,
            };
            rustyrar_core::create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            let target = base.join("destino");
            std::fs::create_dir(&target).unwrap();
            let options = ExtractOptions {
                archive_path: zip,
                target: ExtractTarget::Here,
                password: None,
                selected_entries: vec!["p/a/b/um.txt".into(), "p/a/b/sub/dois.txt".into(), "p/a/b/sub/foto.dds".into()],
                overwrite: false,
                convert: true,
                decompile: false,
            };
            let (tx, rx) = channel();
            let source = Source::Package { options, dir: "p/a/b".into(), names: vec!["um.txt".into(), "sub".into()] };
            let state = state(source, None, tx, egui::Context::default()).unwrap();
            let data = data_object(state.clone()).unwrap();
            let temp = state.temp_path();
            // Antes de soltar, os nomes já aparecem, mas nada foi extraído.
            let mut medium = unsafe { data.GetData(&format()) }.unwrap();
            unsafe { ReleaseStgMedium(&mut medium) };
            assert!(!temp.exists());
            let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(target.as_os_str()), None) }.unwrap();
            let drop: IDropTarget = unsafe { item.BindToHandler(None, &BHID_SFUIObject) }.unwrap();
            let mut effect = DROPEFFECT_COPY;
            unsafe {
                drop.DragEnter(&data, MK_LBUTTON, POINTL::default(), &mut effect).unwrap();
                assert_eq!(effect, DROPEFFECT_COPY);
                state.released.store(true, Relaxed);
                drop.Drop(&data, MK_LBUTTON, POINTL::default(), &mut effect).unwrap();
            }
            wait("a cópia", || target.join("um.txt").exists() && target.join("sub/dois.txt").exists() && !state.copying.load(Relaxed));
            assert_eq!(std::fs::read_to_string(target.join("sub/dois.txt")).unwrap(), "22");
            assert_eq!(std::fs::read_dir(&target).unwrap().count(), 2);
            assert!(target.join("sub/foto.png").exists());
            assert!(matches!(rx.try_recv(), Ok(Msg::Dragged(Ok((3, 0))))));
            // O Explorer avisou que terminou, e a pasta temporária sumiu.
            wait("a limpeza", || !temp.exists());
            std::fs::remove_dir_all(&base).unwrap();
        }

        #[test]
        fn colar_no_explorer_extrai_na_hora() {
            let _alone = isolate();
            let base = std::env::temp_dir().join(format!("codrar-colar-{}", std::process::id()));
            for d in ["p/sub", "um", "dois", "tres"] {
                std::fs::create_dir_all(base.join(d)).unwrap();
            }
            std::fs::write(base.join("p/a.txt"), "aaa").unwrap();
            std::fs::write(base.join("p/sub/b.txt"), "b").unwrap();
            let zip = base.join("teste.zip");
            let create = rustyrar_core::CreateOptions {
                inputs: vec![base.join("p")],
                output_path: zip.clone(),
                format: rustyrar_core::ArchiveFormat::Zip,
                level: rustyrar_core::CompressionLevel::Fast,
                password: None,
                threads: 0,
            };
            rustyrar_core::create_archive(&create, &ProgressTracker::noop("teste"), &CancelToken::new()).unwrap();
            let options = ExtractOptions {
                archive_path: zip,
                target: ExtractTarget::Here,
                password: None,
                selected_entries: vec!["p/a.txt".into(), "p/sub/b.txt".into()],
                overwrite: true,
                convert: false,
                decompile: false,
            };
            let source = Source::Package { options, dir: "p".into(), names: vec!["a.txt".into(), "sub".into()] };
            let clip = |cut| Clip::new(source.clone(), cut, channel().0, egui::Context::default()).unwrap();
            let there = |d: &str| base.join(d).join("a.txt").exists() && base.join(d).join("sub/b.txt").exists();

            // Copiar: nada sai do pacote antes de colar, e dá para colar em vários lugares.
            let c = clip(false);
            assert!(c.current() && has_files() && !c.state.temp_path().exists());
            shell_paste(&base.join("um"));
            wait("a primeira cópia", || there("um") && !c.state.copying.load(Relaxed));
            shell_paste(&base.join("dois"));
            wait("a segunda cópia", || there("dois") && !c.state.copying.load(Relaxed));
            assert!(c.current() && !c.taken());
            let (files, cut) = clipboard_files().unwrap();
            assert!(files.len() == 2 && files.iter().all(|f| f.exists()) && !cut);

            // Recortar: quem cola leva os arquivos, e isso aparece aqui.
            let temp = c.state.temp_path();
            let new = clip(true);
            assert!(!c.current() && new.current());
            drop(c);
            assert!(!temp.exists());
            shell_paste(&base.join("tres"));
            wait("o recorte", || there("tres") && new.taken());
            new.clear();
            assert!(!new.current() && !has_files() && clipboard_files().is_none());

            // Um texto copiado chega ao Windows inteiro, e toma o lugar do que havia.
            copy_text("ação\nfim").unwrap();
            let raw: Vec<u16> = read(CF_UNICODETEXT.0).unwrap().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            assert_eq!((String::from_utf16(&raw).unwrap().as_str(), clipboard_text().as_deref()), ("ação\r\nfim", Some("ação\nfim")));

            // Arquivos do disco continuam para colar depois que o programa fecha.
            let disk = Clip::new(Source::Files(vec![base.join("p/a.txt")]), true, channel().0, egui::Context::default()).unwrap();
            disk.leave();
            drop(disk);
            assert_eq!(clipboard_files(), Some((vec![base.join("p/a.txt")], true)));
            clear();
            std::fs::remove_dir_all(&base).unwrap();
        }
    }
}

#[cfg(not(windows))]
compile_error!("a janela do CODRAR só existe para Windows");
pub use imp::*;
