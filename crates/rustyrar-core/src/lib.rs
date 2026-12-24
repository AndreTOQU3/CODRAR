pub mod detect;
pub mod formats;
pub mod gsc;
pub mod change;
pub mod compare;
pub mod games;
pub mod health;
pub mod library;
pub mod model;
pub mod ops;
pub mod pending;
pub mod preview;
pub mod project;
pub mod progress;
pub mod rename;
pub mod scene;
pub mod scripts;
pub mod security;
pub mod sounds;
pub mod texts;
pub mod tools;

use codrar_formats::lang::tr;
use thiserror::Error;

pub use detect::{archive_folder_stem, detect_by_extension, detect_format};
pub use change::{ChangeOptions, ChangeSummary, Existing, Graft, NewModel, Stamp, can_graft, change_package, origins};
pub use model::{
    ArchiveEntry, ArchiveFormat, ArchiveListing, CompressionLevel, CreateOptions, ExtractOptions,
    ExtractTarget, OperationSummary, PreviewContent, TestSummary,
};
pub use ops::{
    convert_media, create_archive, encode_png, extract_archive, list_archive, preview_entry, read_entry,
    resolve_extract_destination, test_archive,
};
pub use codrar_formats as cod;
pub use formats::cod_fmt::close as close_cod_archive;
pub use pending::{Applied, apply_package};
pub use progress::{CancelToken, ProgressEvent, ProgressTracker};
pub use security::{normalize_archive_entry_path, sanitize_extract_path};

#[derive(Debug, Error)]
pub enum RustyRarError {
    #[error("{m}: {0}", m = tr("Erro de arquivo", "File error"))]
    Io(#[from] std::io::Error),

    #[error("{m}: {0}", m = tr("Erro no ZIP", "ZIP error"))]
    Zip(#[from] zip::result::ZipError),

    #[error("{m}: {0}", m = tr("Erro no 7z", "7z error"))]
    SevenZ(String),

    #[error("{m}: {0}", m = tr("Erro no RAR", "RAR error"))]
    Rar(String),

    #[error("{m}: {0}", m = tr("formato não suportado", "unsupported format"))]
    UnsupportedFormat(String),

    #[error("{m} '{entry}': {reason}", m = tr("caminho inseguro bloqueado em", "unsafe path blocked in"))]
    UnsafePath { entry: String, reason: String },

    #[error("{m}", m = tr("este arquivo precisa de senha", "this file needs a password"))]
    PasswordRequired,

    #[error("{m}", m = tr("senha incorreta", "wrong password"))]
    InvalidPassword,

    #[error("{m}: {0}", m = tr("item não encontrado no pacote", "item not found in the package"))]
    EntryNotFound(String),

    #[error("{m}: {0}", m = tr("o arquivo de destino já existe", "the destination file already exists"))]
    AlreadyExists(String),

    /// Itens do pacote que os arquivos novos substituiriam, e se há também arquivos que não substituem nada.
    #[error("{m}: {}", .names.join(", "), m = tr("o pacote já tem itens com o mesmo nome", "the package already has items with the same name"))]
    Replaces { names: Vec<String>, others: bool },

    #[error("{m}: {0}", m = tr("entrada inválida", "invalid input"))]
    InvalidInput(String),

    #[error("{m}", m = tr("operação cancelada", "operation cancelled"))]
    Cancelled,

    #[error("{0}")]
    Other(String),
}
