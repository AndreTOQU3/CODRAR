use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::RustyRarError;

/// Cooperative cancellation and pause token shared across worker threads.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn wait_if_paused(&self) -> Result<(), RustyRarError> {
        while self.is_paused() {
            if self.is_cancelled() {
                return Err(RustyRarError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(35));
        }
        if self.is_cancelled() {
            Err(RustyRarError::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn check(&self) -> Result<(), RustyRarError> {
        if self.is_cancelled() {
            Err(RustyRarError::Cancelled)
        } else {
            self.wait_if_paused()
        }
    }
}

/// Live progress snapshot emitted to CLI or Desktop UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub operation: String,
    pub current_file: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub elapsed_ms: u64,
    pub eta_ms: Option<u64>,
    pub speed_mb_s: f64,
    pub percent: f64,
    pub paused: bool,
}

/// Barra de 0 a 1 dividida em etapas. Cada etapa anda dentro da faixa dela, e a barra nunca volta.
#[derive(Debug, Clone, Copy)]
struct Bar {
    /// Faixa da operação inteira que o trabalho atual ocupa.
    scope: (f64, f64),
    /// Faixa da etapa atual, dentro de `scope`.
    stage: (f64, f64),
    /// Andamento da etapa quando ela não é medida pelos arquivos e bytes prontos.
    fraction: Option<f64>,
    shown: f64,
}

/// Thread-safe progress tracker with throttled callback emission.
pub struct ProgressTracker {
    operation: String,
    started: Instant,
    files_done: AtomicU64,
    files_total: AtomicU64,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
    last_emit_ms: AtomicU64,
    paused: AtomicBool,
    current_file: std::sync::Mutex<String>,
    bar: std::sync::Mutex<Bar>,
    callback: Arc<dyn Fn(ProgressEvent) + Send + Sync>,
}

impl ProgressTracker {
    pub fn new(
        operation: impl Into<String>,
        files_total: u64,
        bytes_total: u64,
        callback: impl Fn(ProgressEvent) + Send + Sync + 'static,
    ) -> Self {
        Self {
            operation: operation.into(),
            started: Instant::now(),
            files_done: AtomicU64::new(0),
            files_total: AtomicU64::new(files_total),
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(bytes_total),
            last_emit_ms: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            current_file: std::sync::Mutex::new(String::new()),
            bar: std::sync::Mutex::new(Bar { scope: (0.0, 1.0), stage: (0.0, 1.0), fraction: None, shown: 0.0 }),
            callback: Arc::new(callback),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
        self.maybe_emit(true);
    }

    pub fn noop(operation: impl Into<String>) -> Self {
        Self::new(operation, 0, 0, |_| {})
    }

    pub fn set_totals(&self, files_total: u64, bytes_total: u64) {
        self.files_total.store(files_total, Ordering::Relaxed);
        self.bytes_total.store(bytes_total, Ordering::Relaxed);
    }

    pub fn set_current_file(&self, name: impl Into<String>) {
        if let Ok(mut guard) = self.current_file.lock() {
            *guard = name.into();
        }
        self.maybe_emit(false);
    }

    pub fn inc_files(&self, delta: u64) {
        self.files_done.fetch_add(delta, Ordering::Relaxed);
        self.maybe_emit(false);
    }

    pub fn inc_bytes(&self, delta: u64) {
        self.bytes_done.fetch_add(delta, Ordering::Relaxed);
        self.maybe_emit(false);
    }

    /// Fim do trabalho atual: a barra vai até o fim da faixa dele.
    pub fn finish(&self) {
        self.change_bar(|b| (b.stage, b.fraction) = ((0.0, 1.0), Some(1.0)));
        self.maybe_emit(true);
    }

    fn change_bar(&self, f: impl FnOnce(&mut Bar)) {
        f(&mut self.bar.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Reserva uma faixa da barra (0 a 1) para o trabalho que começa agora.
    pub fn scope(&self, from: f64, to: f64) {
        self.change_bar(|b| (b.scope, b.stage, b.fraction) = ((from, to), (0.0, 1.0), None));
    }

    /// Como `scope`, para um trabalho que conta os próprios arquivos e bytes do zero.
    pub fn begin(&self, from: f64, to: f64) {
        [&self.files_done, &self.files_total, &self.bytes_done, &self.bytes_total].iter().for_each(|n| n.store(0, Ordering::Relaxed));
        self.scope(from, to);
    }

    /// Começa uma etapa que ocupa uma faixa (0 a 1) do trabalho atual, medida em arquivos e bytes.
    pub fn stage(&self, from: f64, to: f64) {
        self.change_bar(|b| (b.stage, b.fraction) = ((from, to), None));
    }

    /// Andamento da etapa atual, quando ela tem outra medida.
    pub fn fraction(&self, done: u64, total: u64) {
        self.change_bar(|b| b.fraction = Some(done as f64 / total.max(1) as f64));
        self.maybe_emit(false);
    }

    pub fn snapshot(&self) -> ProgressEvent {
        let elapsed = self.started.elapsed();
        let elapsed_ms = elapsed.as_millis() as u64;
        let bytes_done = self.bytes_done.load(Ordering::Relaxed);
        let bytes_total = self.bytes_total.load(Ordering::Relaxed);
        let files_done = self.files_done.load(Ordering::Relaxed);
        let files_total = self.files_total.load(Ordering::Relaxed);
        let secs = elapsed.as_secs_f64();
        let speed_mb_s = if secs > 0.001 {
            (bytes_done as f64 / (1024.0 * 1024.0)) / secs
        } else {
            0.0
        };
        let counted = if bytes_total > 0 {
            bytes_done as f64 / bytes_total as f64
        } else if files_total > 0 {
            files_done as f64 / files_total as f64
        } else {
            0.0
        };
        let mut percent = 0.0;
        self.change_bar(|b| {
            let within = |(from, to): (f64, f64), f: f64| from + (to - from) * f.clamp(0.0, 1.0);
            b.shown = b.shown.max(within(b.scope, within(b.stage, b.fraction.unwrap_or(counted))));
            percent = b.shown * 100.0;
        });
        let paused = self.paused.load(Ordering::Relaxed);
        let eta_ms = if bytes_total > bytes_done && speed_mb_s > 0.01 {
            let remaining = (bytes_total - bytes_done) as f64;
            let bytes_per_sec = speed_mb_s * 1024.0 * 1024.0;
            Some(((remaining / bytes_per_sec) * 1000.0).round() as u64)
        } else {
            None
        };
        let current_file = self
            .current_file
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        ProgressEvent {
            operation: self.operation.clone(),
            current_file,
            files_done,
            files_total,
            bytes_done,
            bytes_total,
            elapsed_ms,
            eta_ms,
            speed_mb_s,
            percent,
            paused,
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn maybe_emit(&self, force: bool) {
        let now_ms = self.started.elapsed().as_millis() as u64;
        if !force {
            let prev = self.last_emit_ms.load(Ordering::Relaxed);
            if now_ms.saturating_sub(prev) < 60 {
                return;
            }
            if self
                .last_emit_ms
                .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
            {
                return;
            }
        }
        (self.callback)(self.snapshot());
    }
}

/// Arquivo de origem cuja posição de leitura move a barra. Serve aos formatos que são um fluxo só,
/// em que o tamanho final não é conhecido.
pub struct SourceReader<'a> {
    inner: std::fs::File,
    read: u64,
    total: u64,
    tracker: &'a ProgressTracker,
}

impl<'a> SourceReader<'a> {
    pub fn open(path: &std::path::Path, tracker: &'a ProgressTracker) -> io::Result<Self> {
        let inner = std::fs::File::open(path)?;
        let total = inner.metadata()?.len();
        Ok(Self { inner, read: 0, total, tracker })
    }
}

impl Read for SourceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        self.tracker.fraction(self.read, self.total);
        Ok(n)
    }
}

/// Reader wrapper that tracks processed bytes and aborts promptly on cancellation.
pub struct TrackedReader<'a, R> {
    inner: R,
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
}

impl<'a, R> TrackedReader<'a, R> {
    pub fn new(inner: R, tracker: &'a ProgressTracker, cancel: &'a CancelToken) -> Self {
        Self {
            inner,
            tracker,
            cancel,
        }
    }
}

impl<R: Read> Read for TrackedReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.cancel
            .wait_if_paused()
            .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "operation cancelled"))?;
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.tracker.inc_bytes(n as u64);
        }
        Ok(n)
    }
}

/// Writer wrapper that tracks processed bytes and aborts promptly on cancellation.
pub struct TrackedWriter<'a, W> {
    inner: W,
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
}

impl<'a, W> TrackedWriter<'a, W> {
    pub fn new(inner: W, tracker: &'a ProgressTracker, cancel: &'a CancelToken) -> Self {
        Self {
            inner,
            tracker,
            cancel,
        }
    }

    pub fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: Write> Write for TrackedWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.cancel
            .wait_if_paused()
            .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "operation cancelled"))?;
        let n = self.inner.write(buf)?;
        if n > 0 {
            self.tracker.inc_bytes(n as u64);
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
