//! Deteccion y exportacion de texturas DDS embebidas.
//!
//! En los recursos de Beenox el payload DDS no empieza necesariamente en el
//! offset 0: la cabecera propietaria del recurso puede ocupar desde unos pocos
//! bytes hasta varios kilobytes. Por eso se busca el magic `DDS ` en una
//! ventana inicial (8 KB por defecto) y se valida la cabecera antes de
//! aceptarlo.

use std::path::Path;

use image::ImageFormat;

use crate::error::{AssetError, Result};

/// Ventana por defecto de busqueda del magic DDS.
pub const DEFAULT_SEARCH_WINDOW: usize = 8192;
const DDS_MAGIC: &[u8; 4] = b"DDS ";
const HEADER_AFTER_MAGIC: usize = 124;

/// Formato de pixel de la textura.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DdsFormat {
    /// BC1 / DXT1 (RGB, 8 bytes por bloque).
    Bc1,
    /// BC2 / DXT3 (RGBA, 16 bytes por bloque).
    Bc2,
    /// BC3 / DXT5 (RGBA, 16 bytes por bloque).
    Bc3,
    /// BC4 / ATI1 (canal unico, 8 bytes por bloque).
    Bc4,
    /// BC5 / ATI2 (dos canales, 16 bytes por bloque).
    Bc5,
    /// BC7 (16 bytes por bloque, via cabecera DX10).
    Bc7,
    /// 32 bits sin comprimir (BGRA/RGBA).
    Uncompressed32,
    /// Cualquier otro formato no reconocido.
    Unknown(u32),
}

impl DdsFormat {
    fn from_fourcc(fourcc: &[u8; 4], dxgi: Option<u32>) -> Self {
        match fourcc {
            b"DXT1" => Self::Bc1,
            b"DXT3" => Self::Bc2,
            b"DXT5" => Self::Bc3,
            b"ATI1" | b"BC4U" => Self::Bc4,
            b"ATI2" | b"BC5U" => Self::Bc5,
            b"DX10" => match dxgi {
                Some(71) | Some(72) => Self::Bc1,
                Some(74) | Some(75) => Self::Bc2,
                Some(77) | Some(78) => Self::Bc3,
                Some(80) => Self::Bc4,
                Some(83) => Self::Bc5,
                Some(98) | Some(99) => Self::Bc7,
                Some(other) => Self::Unknown(other),
                None => Self::Unknown(0),
            },
            _ => Self::Unknown(0),
        }
    }

    /// Nombre legible (y equivalente BC).
    pub fn name(self) -> &'static str {
        match self {
            Self::Bc1 => "BC1/DXT1",
            Self::Bc2 => "BC2/DXT3",
            Self::Bc3 => "BC3/DXT5",
            Self::Bc4 => "BC4/ATI1",
            Self::Bc5 => "BC5/ATI2",
            Self::Bc7 => "BC7",
            Self::Uncompressed32 => "RGBA8/BGRA8",
            Self::Unknown(_) => "desconocido",
        }
    }

    fn bytes_per_block(self) -> Option<usize> {
        match self {
            Self::Bc1 | Self::Bc4 => Some(8),
            Self::Bc2 | Self::Bc3 | Self::Bc5 | Self::Bc7 => Some(16),
            Self::Uncompressed32 | Self::Unknown(_) => None,
        }
    }
}

/// Resultado del parseo de una cabecera DDS.
#[derive(Debug, Clone)]
pub struct DdsInfo {
    /// Offset del magic `DDS ` dentro del recurso.
    pub offset: usize,
    /// Offset del primer byte de datos de textura.
    pub data_offset: usize,
    pub width: u32,
    pub height: u32,
    pub mipmaps: u32,
    pub depth: u32,
    pub format: DdsFormat,
    pub fourcc: [u8; 4],
    pub compressed_size: Option<usize>,
}

impl DdsInfo {
    /// Tamano total esperado de la textura (todos los mips), si es calculable.
    pub fn expected_data_size(&self) -> Option<usize> {
        if let Some(block_bytes) = self.format.bytes_per_block() {
            let mut total = 0usize;
            let levels = self.mipmaps.max(1) as usize;
            for level in 0..levels {
                let w = (self.width >> level).max(1);
                let h = (self.height >> level).max(1);
                let blocks = w.div_ceil(4) as usize * h.div_ceil(4) as usize;
                total += blocks * block_bytes;
            }
            Some(total)
        } else if self.format == DdsFormat::Uncompressed32 {
            let mut total = 0usize;
            for level in 0..self.mipmaps.max(1) as usize {
                let w = (self.width >> level).max(1) as usize;
                let h = (self.height >> level).max(1) as usize;
                total += w * h * 4;
            }
            Some(total)
        } else {
            None
        }
    }

    /// Tamano de datos realmente disponible tras la cabecera.
    pub fn available_data(&self, entry_len: usize) -> usize {
        entry_len.saturating_sub(self.data_offset)
    }
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
}

/// Busca y parsea una cabecera DDS en los primeros `window` bytes.
pub fn find(data: &[u8], window: usize) -> Option<DdsInfo> {
    let limit = data.len().min(window);
    let haystack = &data[..limit];
    let mut from = 0usize;
    while let Some(relative) = haystack[from..]
        .windows(4)
        .position(|candidate| candidate == DDS_MAGIC)
    {
        let offset = from + relative;
        if let Some(info) = parse_at(data, offset) {
            return Some(info);
        }
        from = offset + 1;
        if from + 4 > haystack.len() {
            break;
        }
    }
    None
}

/// Comprueba si el recurso contiene una textura DDS valida.
pub fn is_dds(data: &[u8]) -> bool {
    find(data, DEFAULT_SEARCH_WINDOW).is_some()
}

fn parse_at(data: &[u8], offset: usize) -> Option<DdsInfo> {
    let header = offset.checked_add(4)?;
    let end = header.checked_add(HEADER_AFTER_MAGIC)?;
    if end > data.len() {
        return None;
    }
    let size = u32_at(data, header)?;
    if size != 124 {
        return None;
    }
    let height = u32_at(data, header + 8)?;
    let width = u32_at(data, header + 12)?;
    let depth = u32_at(data, header + 20).unwrap_or(0);
    let mipmaps = u32_at(data, header + 24).unwrap_or(0).max(1);
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return None;
    }
    let pf_size = u32_at(data, header + 72)?;
    if pf_size != 32 {
        return None;
    }
    let fourcc = data.get(header + 80..header + 84)?.try_into().ok()?;
    let bits = u32_at(data, header + 84).unwrap_or(0);
    let mut data_offset = end;
    let mut dxgi = None;
    if &fourcc == b"DX10" {
        dxgi = u32_at(data, end);
        data_offset = end.checked_add(20)?;
    }
    let mut format = DdsFormat::from_fourcc(&fourcc, dxgi);
    if matches!(format, DdsFormat::Unknown(_)) && bits == 32 {
        format = DdsFormat::Uncompressed32;
    }
    if data_offset > data.len() {
        return None;
    }
    let mut info = DdsInfo {
        offset,
        data_offset,
        width,
        height,
        mipmaps,
        depth,
        format,
        fourcc,
        compressed_size: None,
    };
    info.compressed_size = info.expected_data_size();
    Some(info)
}

/// Imagen RGBA8 decodificada, lista para subir a la GPU.
#[derive(Debug, Clone)]
pub struct RgbaImageData {
    pub width: u32,
    pub height: u32,
    /// Pixels en orden RGBA, 4 bytes por pixel.
    pub pixels: Vec<u8>,
}

/// Decodifica el DDS que empieza en `info.offset` a RGBA8.
///
/// Es el *fallback* cuando el backend grafico no soporta texturas BC. Para los
/// formatos comprimidos se apoya en el decodificador DDS de `image`.
pub fn decode_rgba(data: &[u8], info: &DdsInfo) -> Result<RgbaImageData> {
    let available = data.len().saturating_sub(info.offset);
    if let Some(expected) = info.expected_data_size() {
        let total = info.data_offset - info.offset + expected;
        if total > available {
            return Err(AssetError::InvalidDds(format!(
                "DDS truncado: se esperaban {total} bytes desde el offset {} y solo hay {available}",
                info.offset
            )));
        }
    }
    if info.format == DdsFormat::Uncompressed32 {
        return decode_uncompressed32(data, info);
    }
    let image = image::load_from_memory_with_format(&data[info.offset..], ImageFormat::Dds)
        .map_err(|error| AssetError::InvalidDds(format!("no se pudo decodificar: {error}")))?
        .to_rgba8();
    Ok(RgbaImageData {
        width: image.width(),
        height: image.height(),
        pixels: image.into_raw(),
    })
}

/// Exporta el DDS embebido en `entry` a un PNG en `out`.
pub fn export_png(entry: &[u8], out: &Path) -> Result<DdsInfo> {
    let info = find(entry, DEFAULT_SEARCH_WINDOW).ok_or(AssetError::DdsNotFound {
        window: DEFAULT_SEARCH_WINDOW,
    })?;
    export_png_at(entry, &info, out)?;
    Ok(info)
}

/// Exporta el DDS que comienza en `info.offset` dentro de `data` a un PNG.
///
/// `data` debe contener la textura completa. A diferencia de [`export_png`] no
/// vuelve a buscar el magic, por lo que sirve para recorrer todas las texturas
/// de un flujo logico ya escaneado.
pub fn export_png_at(data: &[u8], info: &DdsInfo, out: &Path) -> Result<()> {
    let available = data.len().saturating_sub(info.offset);
    if let Some(expected) = info.expected_data_size() {
        let total = info.data_offset - info.offset + expected;
        if total > available {
            return Err(AssetError::InvalidDds(format!(
                "DDS truncado: se esperaban {total} bytes desde el offset {} y solo hay {available}",
                info.offset
            )));
        }
    }
    if info.format == DdsFormat::Uncompressed32 {
        let decoded = decode_uncompressed32(data, info)?;
        let image = image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.pixels)
            .ok_or_else(|| AssetError::InvalidDds("dimensiones RGBA invalidas".to_string()))?;
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        image.save(out)?;
        return Ok(());
    }
    let image = image::load_from_memory_with_format(&data[info.offset..], ImageFormat::Dds)
        .map_err(|error| AssetError::InvalidDds(format!("no se pudo decodificar: {error}")))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image.save(out)?;
    Ok(())
}

/// Decodifica una textura de 32 bits sin comprimir usando las mascaras de canal
/// de la cabecera. El decodificador DDS de `image` no soporta este caso.
fn decode_uncompressed32(data: &[u8], info: &DdsInfo) -> Result<RgbaImageData> {
    let header = info.offset + 4;
    let bits = u32_at(data, header + 84).unwrap_or(0);
    if bits != 32 {
        return Err(AssetError::InvalidDds(format!(
            "formato sin comprimir de {bits} bits no soportado"
        )));
    }
    let mask = |offset: usize| u32_at(data, header + offset).unwrap_or(0);
    let rmask = mask(88);
    let gmask = mask(92);
    let bmask = mask(96);
    let amask = mask(100);

    let width = info.width;
    let height = info.height;
    let needed = width as usize * height as usize * 4;
    let start = info.data_offset;
    if start + needed > data.len() {
        return Err(AssetError::InvalidDds(format!(
            "textura sin comprimir truncada: faltan {} bytes",
            start + needed - data.len()
        )));
    }

    let mut pixels = Vec::with_capacity(needed);
    for index in 0..(width as usize * height as usize) {
        let offset = start + index * 4;
        let value = u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        pixels.push(extract_channel(value, rmask));
        pixels.push(extract_channel(value, gmask));
        pixels.push(extract_channel(value, bmask));
        pixels.push(if amask == 0 {
            255
        } else {
            extract_channel(value, amask)
        });
    }
    Ok(RgbaImageData {
        width,
        height,
        pixels,
    })
}

fn extract_channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    let channel = (value & mask) >> shift;
    if max == 0 {
        0
    } else {
        ((u64::from(channel) * 255 + u64::from(max) / 2) / u64::from(max)) as u8
    }
}

/// Una textura DDS localizada dentro de un flujo logico completo.
#[derive(Debug, Clone)]
pub struct TextureResource {
    /// Offset absoluto del magic `DDS ` en el flujo.
    pub offset: usize,
    /// Tamano total del DDS (cabecera + todos los mips).
    pub total_size: usize,
    /// Nombre del recurso leido del encabezado propietario, si existe.
    pub name: Option<String>,
    /// Hash del recurso `0x26` que contiene la textura (coincide con el hash
    /// del slot de material).
    pub hash: Option<u32>,
    pub info: DdsInfo,
}

impl TextureResource {
    /// Bytes crudos del DDS (listos para escribir un `.dds`).
    pub fn bytes<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.offset..self.offset + self.total_size]
    }

    /// Nombre de archivo seguro (sin caracteres problematicos).
    pub fn file_stem(&self, index: usize) -> String {
        match &self.name {
            Some(name) => {
                let sanitized: String = name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | ']') {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                format!("{index:05}_{sanitized}")
            }
            None => format!("{index:05}_texture"),
        }
    }
}

/// Recorre `data` y devuelve todas las texturas DDS completas.
///
/// Se valida la cabecera y se exige que todo el chain de mips este presente en
/// el flujo. Las texturas se ordenan por offset y no se solapan.
pub fn scan_textures(data: &[u8]) -> Vec<TextureResource> {
    let mut resources = Vec::new();
    let mut cursor = 0usize;
    while cursor + 4 <= data.len() {
        let Some(relative) = data[cursor..].iter().position(|byte| *byte == DDS_MAGIC[0]) else {
            break;
        };
        let offset = cursor + relative;
        cursor = offset + 1;
        let Some(info) = parse_at(data, offset) else {
            continue;
        };
        let Some(expected) = info.expected_data_size() else {
            continue;
        };
        let total_size = info.data_offset - info.offset + expected;
        if offset + total_size > data.len() {
            continue;
        }
        let name = resource_name(data, offset);
        let hash = resource_hash(data, offset);
        resources.push(TextureResource {
            offset,
            total_size,
            name,
            hash,
            info,
        });
        cursor = offset + total_size;
    }
    resources
}

/// Lee el hash del recurso `0x26` que contiene la textura.
///
/// El DDS va precedido por una cabecera propietaria de 140 bytes cuyo inicio a
/// su vez sigue la firma de recurso `26 00 00 00 01 00 01 00`. El hash esta en
/// `resource_start + 24`.
fn resource_hash(data: &[u8], dds_offset: usize) -> Option<u32> {
    const RESOURCE_SIG: [u8; 8] = [0x26, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00];
    const SEARCH_BACK: usize = 4096;
    let lower = dds_offset.saturating_sub(SEARCH_BACK);
    let window = data.get(lower..dds_offset)?;
    let relative = window
        .windows(RESOURCE_SIG.len())
        .rposition(|candidate| candidate == RESOURCE_SIG)?;
    let resource_start = lower + relative;
    let hash_offset = resource_start.checked_add(24)?;
    let bytes = data.get(hash_offset..hash_offset + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Lee el nombre del encabezado de 140 bytes que precede al DDS.
///
/// En los recursos de Beenox el nombre ocupa 64 bytes en `dds_offset - 104`
/// (el DDS empieza tras una cabecera de 152 bytes y el nombre esta en +48).
fn resource_name(data: &[u8], dds_offset: usize) -> Option<String> {
    const NAME_BACK: usize = 104;
    const NAME_LEN: usize = 64;
    let start = dds_offset.checked_sub(NAME_BACK)?;
    let raw = data.get(start..start + NAME_LEN)?;
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    let name = &raw[..end];
    if name.len() < 3 || !name.iter().all(|byte| (0x20..=0x7E).contains(byte)) {
        return None;
    }
    Some(String::from_utf8_lossy(name).into_owned())
}
