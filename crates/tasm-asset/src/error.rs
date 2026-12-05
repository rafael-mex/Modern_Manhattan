use std::path::PathBuf;

/// Errores de la capa de assets.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),

    #[error("{path}: cabecera PKZ truncada")]
    TruncatedHeader { path: PathBuf },

    #[error("{path}: magic 0x{magic:08X} no es el estandar 0xBABEB1B0")]
    NotStandard { path: PathBuf, magic: u32 },

    #[error("{path}: cabecera PKZ invalida ({reason})")]
    InvalidHeader { path: PathBuf, reason: String },

    #[error("{path}: descompresion fallida en la pagina {page}: {reason}")]
    Inflate {
        path: PathBuf,
        page: usize,
        reason: String,
    },

    #[error("{path}: entrada {index} fuera de rango (0..{count})")]
    EntryOutOfRange {
        path: PathBuf,
        index: usize,
        count: usize,
    },

    #[error("{path}: flujo logico truncado (se esperaban {expected} bytes, hay {actual})")]
    TruncatedStream {
        path: PathBuf,
        expected: usize,
        actual: usize,
    },

    #[error("no se encontro el magic DDS en los primeros {window} bytes")]
    DdsNotFound { window: usize },

    #[error("cabecera DDS invalida: {0}")]
    InvalidDds(String),

    #[error("error de imagen: {0}")]
    Image(#[from] image::ImageError),
}

pub type Result<T> = std::result::Result<T, AssetError>;
