//! Escaneo de metadatos de entradas descomprimidas.
//!
//! No existe una tabla de nombres en el PKZ: cada recurso lleva su propio
//! encabezado serializado con cadenas embebidas. Este modulo lee los primeros
//! bytes de cada entrada para extraer un nombre probable, los magic bytes y una
//! clasificacion heuristica del tipo de recurso.

use crate::dds;

/// Bytes que se escanean para extraer nombres.
pub const NAME_WINDOW: usize = 512;
/// Bytes que se escanean para firmas y clasificacion.
pub const SIGNATURE_WINDOW: usize = 8192;

/// Tipo probable de recurso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    Dds,
    TextUtf16,
    TextAscii,
    Xml,
    ShaderDx9,
    WwiseRiff,
    WwiseBank,
    Jpeg,
    Png,
    Gzip,
    Zlib,
    Pkz,
    BinaryUnknown,
}

impl ResourceKind {
    /// Etiqueta estable para la base de datos y la CLI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dds => "dds",
            Self::TextUtf16 => "text_utf16",
            Self::TextAscii => "text_ascii",
            Self::Xml => "xml",
            Self::ShaderDx9 => "shader_dx9",
            Self::WwiseRiff => "wwise_riff",
            Self::WwiseBank => "wwise_bank",
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Gzip => "gzip",
            Self::Zlib => "zlib",
            Self::Pkz => "pkz",
            Self::BinaryUnknown => "binary_unknown",
        }
    }

    pub fn parse_kind(value: &str) -> Option<Self> {
        Some(match value {
            "dds" => Self::Dds,
            "text_utf16" => Self::TextUtf16,
            "text_ascii" => Self::TextAscii,
            "xml" => Self::Xml,
            "shader_dx9" => Self::ShaderDx9,
            "wwise_riff" => Self::WwiseRiff,
            "wwise_bank" => Self::WwiseBank,
            "jpeg" => Self::Jpeg,
            "png" => Self::Png,
            "gzip" => Self::Gzip,
            "zlib" => Self::Zlib,
            "pkz" => Self::Pkz,
            "binary_unknown" => Self::BinaryUnknown,
            _ => return None,
        })
    }
}

/// Metadatos extraidos de una entrada.
#[derive(Debug, Clone)]
pub struct EntryMetadata {
    pub detected_name: Option<String>,
    pub magic_hex: String,
    pub kind: ResourceKind,
    /// Detalle opcional (offset de una firma, fourcc, etc.).
    pub detail: Option<String>,
}

/// Escanea una entrada y devuelve sus metadatos.
pub fn scan_entry(data: &[u8]) -> EntryMetadata {
    let (kind, detail) = classify(data);
    EntryMetadata {
        detected_name: best_name(data),
        magic_hex: magic_hex(data),
        kind,
        detail,
    }
}

/// Primeros 8 bytes en hexadecimal (mayusculas), sin separadores.
pub fn magic_hex(data: &[u8]) -> String {
    let take = data.len().min(8);
    let mut out = String::with_capacity(take * 2);
    for byte in &data[..take] {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02X}");
    }
    out
}

/// Clasifica el recurso a partir de firmas y heuristicas de texto.
pub fn classify(data: &[u8]) -> (ResourceKind, Option<String>) {
    if let Some(info) = dds::find(data, SIGNATURE_WINDOW) {
        return (
            ResourceKind::Dds,
            Some(format!(
                "{} {}x{} mips={} @{}",
                info.format.name(),
                info.width,
                info.height,
                info.mipmaps,
                info.offset
            )),
        );
    }
    if data.starts_with(b"RIFF") {
        return (ResourceKind::WwiseRiff, Some("RIFF".into()));
    }
    if find_in_window(data, b"BKHD", SIGNATURE_WINDOW).is_some() {
        return (ResourceKind::WwiseBank, Some("BKHD".into()));
    }
    if let Some(offset) = find_in_window(data, b"CTAB", SIGNATURE_WINDOW) {
        return (ResourceKind::ShaderDx9, Some(format!("CTAB@{offset}")));
    }
    let trimmed = trim_ascii_whitespace(data);
    if trimmed.starts_with(b"<?xml") || trimmed.starts_with(b"<html") {
        return (ResourceKind::Xml, None);
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return (ResourceKind::Jpeg, None);
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        return (ResourceKind::Png, None);
    }
    if data.len() >= 4 && u32::from_le_bytes(data[..4].try_into().unwrap()) == 0xBABE_B1B0 {
        return (ResourceKind::Pkz, None);
    }
    if data.starts_with(&[0x1F, 0x8B]) {
        return (ResourceKind::Gzip, None);
    }
    if looks_like_utf16_text(data) {
        return (ResourceKind::TextUtf16, None);
    }
    if looks_like_ascii_text(data) {
        return (ResourceKind::TextAscii, None);
    }
    if data.len() >= 2 {
        let cmf = u16::from(data[0]);
        let flg = u16::from(data[1]);
        if (cmf & 0x0F) == 8 && ((cmf << 8) | flg) % 31 == 0 {
            return (ResourceKind::Zlib, None);
        }
    }
    (ResourceKind::BinaryUnknown, None)
}

fn find_in_window(data: &[u8], needle: &[u8], window: usize) -> Option<usize> {
    let limit = data.len().min(window);
    data[..limit]
        .windows(needle.len())
        .position(|candidate| candidate == needle)
}

fn trim_ascii_whitespace(data: &[u8]) -> &[u8] {
    let mut start = 0usize;
    while start < data.len() && data[start].is_ascii_whitespace() {
        start += 1;
    }
    &data[start..]
}

fn looks_like_utf16_text(data: &[u8]) -> bool {
    if data.len() < 16 {
        return false;
    }
    let units = data.len() / 2;
    let sample = units.min(SIGNATURE_WINDOW / 2);
    if sample < 8 {
        return false;
    }
    let mut printable = 0usize;
    for index in 0..sample {
        let unit = u16::from_le_bytes([data[index * 2], data[index * 2 + 1]]);
        if is_text_unit(unit) {
            printable += 1;
        }
    }
    printable * 100 >= sample * 80
}

fn is_text_unit(unit: u16) -> bool {
    matches!(unit, 0x09 | 0x0A | 0x0D) || (0x20..=0x7E).contains(&unit)
}

fn looks_like_ascii_text(data: &[u8]) -> bool {
    if data.len() < 16 {
        return false;
    }
    let sample = data.len().min(SIGNATURE_WINDOW);
    let printable = data[..sample]
        .iter()
        .filter(|byte| {
            let value = **byte;
            matches!(value, 0x09 | 0x0A | 0x0D) || (0x20..=0x7E).contains(&value)
        })
        .count();
    printable * 100 >= sample * 90
}

/// Extrae cadenas ASCII y UTF-16LE de los primeros `window` bytes.
pub fn extract_names(data: &[u8], window: usize) -> Vec<String> {
    let limit = data.len().min(window);
    let mut names = ascii_strings(&data[..limit], 4);
    names.extend(utf16_strings(&data[..limit], 4));
    names.sort();
    names.dedup();
    names
}

fn ascii_strings(data: &[u8], minimum: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = Vec::new();
    for &byte in data {
        if (0x20..=0x7E).contains(&byte) {
            current.push(byte);
        } else {
            flush_ascii(&mut current, minimum, &mut out);
        }
    }
    flush_ascii(&mut current, minimum, &mut out);
    out
}

fn flush_ascii(current: &mut Vec<u8>, minimum: usize, out: &mut Vec<String>) {
    if current.len() >= minimum {
        out.push(String::from_utf8_lossy(current).into_owned());
    }
    current.clear();
}

fn utf16_strings(data: &[u8], minimum: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = Vec::new();
    for unit in data.as_chunks::<2>().0 {
        let value = u16::from_le_bytes([unit[0], unit[1]]);
        if (0x20..=0x7E).contains(&value) {
            current.push(value as u8);
        } else {
            flush_ascii(&mut current, minimum, &mut out);
        }
    }
    flush_ascii(&mut current, minimum, &mut out);
    out
}

fn best_name(data: &[u8]) -> Option<String> {
    let names = extract_names(data, NAME_WINDOW);
    names
        .into_iter()
        .map(|name| {
            let score = name_score(&name);
            (score, name)
        })
        .filter(|(score, _)| *score > 0)
        .max_by_key(|(score, _)| *score)
        .map(|(_, name)| name)
}

fn name_score(name: &str) -> i32 {
    if !(4..=96).contains(&name.len()) {
        return -1;
    }
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        return -1;
    }
    let mut score = 0;
    if name.contains('[') && name.contains(']') {
        score += 10;
    }
    if name.contains('_') {
        score += 5;
    }
    if name.contains('.') {
        score += 3;
    }
    if name.contains('\\') || name.contains('/') {
        score += 3;
    }
    if name.chars().any(|c| c.is_ascii_uppercase()) && name.chars().any(|c| c.is_ascii_lowercase())
    {
        score += 2;
    }
    if name.contains(' ') {
        score += 1;
    }
    if (6..=60).contains(&name.len()) {
        score += 1;
    }
    score
}
