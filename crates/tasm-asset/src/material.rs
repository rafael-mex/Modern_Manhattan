//! Materiales y referencias de textura de un recurso `0x26`.
//!
//! El *payload* de un recurso serializado empieza con una cabecera de objeto
//! (`header_len` en `+0`) que contiene, entre otras cosas, el numero de
//! materiales y de bloques de geometria. Tras esa cabecera se serializan los
//! materiales y, despues, los bloques `0x139D` de geometria.
//!
//! Cada material tiene esta forma (offsets relativos al inicio del registro
//! del material, que se localiza por el patron de cabecera
//! `30 03 00 00 .. 31 03 00 00`):
//!
//! ```text
//! +0    u32[7]  cabecera del material (0x330, 1, 4, 0, 0x331, 9, <size>)
//! +28   char[64] nombre del material
//! +92   params (longitud variable)
//! ...   slots de textura de 152 bytes
//! ```
//!
//! Cada slot de textura es:
//!
//! ```text
//! +0    u8[8]   flags (04 00 ff 61 ff ff 61 ff = difusa, 03 ... = normal)
//! +8    char[128] ruta Windows (Y:\SM2012\...\Textura[Hi].dds)
//! +136  u32     hash del recurso DDS asociado
//! +140  u32     flags adicionales
//! ```
//!
//! La cabecera de objeto tambien incluye una lista de *draw calls* que indica
//! el orden en que se dibujan los bloques de geometria (con repeticiones para
//! los bloques que se dividen entre varios materiales). La interpretacion
//! exacta de esa lista no esta confirmada; aqui se expone como
//! [`ObjectHeader::draw_list`] y se usa una agrupacion proporcional para
//! obtener un material por bloque (ver [`MaterialSet::material_for_geometry`]).

use crate::dds::{DdsFormat, TextureResource};

/// Clase de la cabecera de un material.
pub const MATERIAL_CLASS: u32 = 0x330;
/// Segunda clase que aparece en la cabecera de un material.
pub const MATERIAL_CLASS2: u32 = 0x331;
/// Tamano de la cabecera del material (hasta el nombre).
pub const MATERIAL_HEADER_LEN: usize = 28;
/// Longitud del nombre del material.
pub const MATERIAL_NAME_LEN: usize = 64;
/// Tamano de un slot de textura.
pub const TEXTURE_SLOT_LEN: usize = 152;
/// Offset de la ruta dentro del slot.
pub const SLOT_PATH_OFFSET: usize = 8;
/// Longitud de la ruta dentro del slot.
pub const SLOT_PATH_LEN: usize = 128;
/// Offset del hash del recurso DDS dentro del slot.
pub const SLOT_HASH_OFFSET: usize = 136;
/// Firma de un bloque de geometria.
pub const GEOMETRY_SIG: [u8; 8] = [0x9d, 0x13, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00];

/// Tipo de textura de un slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Diffuse,
    Normal,
    Specular,
    Other,
}

impl SlotKind {
    /// Deduce el tipo a partir de los flags y del sufijo del nombre.
    fn classify(flags: &[u8], stem: &str) -> Self {
        let normalized = normalize_stem(stem);
        let base = normalized
            .split_once('[')
            .map(|(head, _)| head)
            .unwrap_or(&normalized)
            .trim_end_matches('_');
        if base.ends_with("_d") {
            return Self::Diffuse;
        }
        if base.ends_with("_n") {
            return Self::Normal;
        }
        if base.ends_with("_s") {
            return Self::Specular;
        }
        match flags.first() {
            Some(4) => Self::Diffuse,
            Some(3) => Self::Normal,
            _ => Self::Other,
        }
    }
}

/// Slot de textura de un material.
#[derive(Debug, Clone)]
pub struct TextureSlot {
    /// Ruta Windows original, tal y como aparece en el recurso.
    pub path: String,
    /// Nombre de archivo sin extension ni directorios.
    pub file_stem: String,
    /// Hash del recurso DDS asociado.
    pub hash: u32,
    /// Flags del slot (8 bytes).
    pub flags: [u8; 8],
    /// Tipo de textura deducido.
    pub kind: SlotKind,
}

impl TextureSlot {
    /// Nombre normalizado (minusculas, sin `.dds`).
    pub fn normalized_stem(&self) -> String {
        normalize_stem(&self.file_stem)
    }
}

/// Material de un recurso.
#[derive(Debug, Clone)]
pub struct Material {
    pub name: String,
    pub record_offset: usize,
    pub slots: Vec<TextureSlot>,
}

impl Material {
    /// Slot de textura **difusa** (albedo) del material.
    ///
    /// Se descartan por completo los slots de mapa normal (`_N[Hi]`) y
    /// especular (`_S[Hi]`): el canal de albedo solo usa el slot difuso
    /// (`_D[Hi]` o flags `0x04`).
    pub fn diffuse_slot(&self) -> Option<&TextureSlot> {
        self.slots
            .iter()
            .find(|slot| slot.kind == SlotKind::Diffuse)
    }

    /// Slot de textura normal, si existe.
    pub fn normal_slot(&self) -> Option<&TextureSlot> {
        self.slots.iter().find(|slot| slot.kind == SlotKind::Normal)
    }
}

/// Dibujo de un bloque de geometria con un material concreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawCall {
    /// Indice del bloque de geometria.
    pub geometry: usize,
    /// Indice del material.
    pub material: usize,
    /// El material venia codificado de forma explicita en los 16 bits altos.
    pub explicit_material: bool,
}

/// Cabecera de objeto del payload.
#[derive(Debug, Clone)]
pub struct ObjectHeader {
    /// Longitud de la cabecera en bytes.
    pub header_len: usize,
    /// Numero de materiales declarado.
    pub material_count: usize,
    /// Variante de cabecera (byte `+29`).
    pub mid: u8,
    /// Numero de bloques de geometria declarado.
    pub geometry_count: usize,
    /// Lista de draw calls en orden de dibujo.
    pub draw_list: Vec<DrawCall>,
    /// Cola de la cabecera (interpretacion desconocida).
    pub tail: Vec<u16>,
}

/// Materiales y cabecera de un recurso.
#[derive(Debug, Clone)]
pub struct MaterialSet {
    pub header: ObjectHeader,
    pub materials: Vec<Material>,
    /// Offset del primer bloque `0x139D` dentro del payload, si existe.
    pub geometry_start: Option<usize>,
}

impl MaterialSet {
    /// Parsea materiales y cabecera de un payload `data[128..]`.
    pub fn parse(payload: &[u8]) -> Option<Self> {
        let header = parse_header(payload)?;
        let geometry_start = find_bytes(payload, &GEOMETRY_SIG, header.header_len);
        let scan_end = geometry_start.unwrap_or(payload.len());

        let mut offsets = Vec::new();
        let mut cursor = header.header_len;
        while cursor + MATERIAL_HEADER_LEN <= scan_end {
            if u32_at(payload, cursor) == Some(MATERIAL_CLASS)
                && u32_at(payload, cursor + 16) == Some(MATERIAL_CLASS2)
            {
                if let Some(name) = c_string(payload, cursor + 28, MATERIAL_NAME_LEN) {
                    if !name.is_empty() {
                        offsets.push((cursor, name));
                    }
                }
            }
            cursor += 1;
        }

        let mut materials = Vec::with_capacity(offsets.len());
        for (index, (offset, name)) in offsets.iter().enumerate() {
            let end = offsets
                .get(index + 1)
                .map(|(next, _)| *next)
                .unwrap_or(scan_end);
            let slots = parse_slots(payload, *offset, end);
            materials.push(Material {
                name: name.clone(),
                record_offset: *offset,
                slots,
            });
        }

        Some(Self {
            header,
            materials,
            geometry_start,
        })
    }

    /// Material asignado a un bloque de geometria (indice 0-based en el orden
    /// en que aparecen los bloques).
    ///
    /// La lista de dibujo guarda el orden en que se pintan los bloques. Los
    /// materiales se serializan en el mismo orden, de modo que el material de
    /// cada draw call se deduce ciclando los materiales (`draw_index %
    /// material_count`). Cuando los 16 bits altos del valor son distintos de
    /// cero, ese valor es un material explicito (una variante del bloque, por
    /// ejemplo el mismo mastil dibujado con otra textura).
    pub fn material_for_geometry(&self, geometry_index: usize) -> usize {
        let count = self.materials.len();
        if count == 0 {
            return 0;
        }
        self.header
            .draw_list
            .iter()
            .find(|call| call.geometry == geometry_index)
            .map(|call| call.material)
            .unwrap_or(geometry_index % count)
    }

    /// Materiales que usan un bloque de geometria (puede ser mas de uno si el
    /// bloque se dibuja varias veces con materiales distintos).
    pub fn materials_for_geometry(&self, geometry_index: usize) -> Vec<usize> {
        let count = self.materials.len();
        if count == 0 {
            return vec![0];
        }
        let mut result = Vec::new();
        for call in &self.header.draw_list {
            if call.geometry == geometry_index && !result.contains(&call.material) {
                result.push(call.material);
            }
        }
        if result.is_empty() {
            result.push(geometry_index % count);
        }
        result
    }

    /// Draw calls asignados a un bloque de geometria, en orden.
    pub fn draw_calls_for_geometry(&self, geometry_index: usize) -> Vec<DrawCall> {
        self.header
            .draw_list
            .iter()
            .copied()
            .filter(|call| call.geometry == geometry_index)
            .collect()
    }

    /// Resuelve el recurso DDS de un slot: primero por hash y despues por
    /// nombre normalizado.
    pub fn resolve_texture<'a>(
        slot: &TextureSlot,
        textures: &'a [TextureResource],
    ) -> Option<&'a TextureResource> {
        if let Some(texture) = textures
            .iter()
            .find(|texture| texture.hash == Some(slot.hash))
        {
            return Some(texture);
        }
        let wanted = slot.normalized_stem();
        textures.iter().find(|texture| {
            texture
                .name
                .as_deref()
                .map(normalize_stem)
                .is_some_and(|name| name == wanted)
        })
    }
}

/// Normaliza el nombre de una textura: minusculas, sin extension `.dds` ni
/// rutas.
pub fn normalize_stem(name: &str) -> String {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let stem = file
        .strip_suffix(".dds")
        .or_else(|| file.strip_suffix(".DDS"))
        .unwrap_or(file);
    stem.to_ascii_lowercase()
}

fn parse_slots(payload: &[u8], material_offset: usize, end: usize) -> Vec<TextureSlot> {
    let mut slots = Vec::new();
    let start = material_offset + MATERIAL_HEADER_LEN + MATERIAL_NAME_LEN;
    if start >= end {
        return slots;
    }
    let region = &payload[start..end.min(payload.len())];
    let mut cursor = 0usize;
    while cursor + 4 <= region.len() {
        let Some(relative) = region[cursor..]
            .windows(3)
            .position(|window| window == b"Y:\\")
        else {
            break;
        };
        let path_start = cursor + relative;
        let Some(slot_start) = path_start.checked_sub(SLOT_PATH_OFFSET) else {
            cursor = path_start + 1;
            continue;
        };
        let path = c_string(region, path_start, SLOT_PATH_LEN);
        let Some(path) = path else {
            cursor = path_start + 1;
            continue;
        };
        if !path.to_ascii_lowercase().ends_with(".dds") {
            cursor = path_start + 1;
            continue;
        }
        let Some(hash) = u32_at(payload, start + slot_start + SLOT_HASH_OFFSET) else {
            cursor = path_start + 1;
            continue;
        };
        let mut flags = [0u8; 8];
        if let Some(bytes) = payload.get(start + slot_start..start + slot_start + 8) {
            flags.copy_from_slice(bytes);
        }
        let file_stem = path
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&path)
            .trim_end_matches(".dds")
            .trim_end_matches(".DDS")
            .to_string();
        let kind = SlotKind::classify(&flags, &file_stem);
        let path_len = path.len();
        slots.push(TextureSlot {
            path,
            file_stem,
            hash,
            flags,
            kind,
        });
        cursor = path_start + path_len.max(1);
    }
    slots
}

fn parse_header(payload: &[u8]) -> Option<ObjectHeader> {
    let header_len = u32_at(payload, 0)? as usize;
    if !(60..=payload.len()).contains(&header_len) {
        return None;
    }
    let counts = payload.get(28..32)?;
    let material_count = counts[0] as usize;
    let mid = counts[1];
    let geometry_count = counts[2] as usize;
    if material_count == 0 || geometry_count == 0 {
        return None;
    }

    // Estructura de la cabecera (offsets relativos al payload):
    //   +0   longitud de la cabecera
    //   +8   caja envolvente (floats)
    //   +28  material_count, mid, geometry_count, 0
    //   +44  distancias/escala (floats)
    //   ...  `56 + 4*(mid/2)` campos escalares
    //   ...  lista de draw calls (u32)
    //   ...  cola de 2*floor((gc-1)/2) u16
    let draw_start = 56 + 4 * (mid as usize / 2);
    let tail_len = 4 * (geometry_count.saturating_sub(1) / 2);
    let available = header_len.checked_sub(draw_start + tail_len)?;
    let draw_count = available / 4;
    let mut tail = Vec::new();
    let tail_offset = header_len - tail_len;
    let mut tail_cursor = tail_offset;
    while tail_cursor + 2 <= header_len {
        tail.push(u16_at(payload, tail_cursor)?);
        tail_cursor += 2;
    }

    let mut draw_list = Vec::with_capacity(draw_count);
    for index in 0..draw_count {
        let value = u32_at(payload, draw_start + index * 4)?;
        let geometry = (value & 0xffff) as usize;
        let explicit = value >> 16 != 0;
        let material = if explicit {
            (value >> 16) as usize
        } else {
            index % material_count
        };
        if geometry >= geometry_count || material >= material_count {
            draw_list.clear();
            break;
        }
        draw_list.push(DrawCall {
            geometry,
            material,
            explicit_material: explicit,
        });
    }
    Some(ObjectHeader {
        header_len,
        material_count,
        mid,
        geometry_count,
        draw_list,
        tail,
    })
}

fn find_bytes(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|relative| from + relative)
}

fn c_string(data: &[u8], start: usize, max: usize) -> Option<String> {
    let end = start.checked_add(max)?.min(data.len());
    let raw = data.get(start..end)?;
    let nul = raw.iter().position(|byte| *byte == 0)?;
    if nul == 0 {
        return None;
    }
    let bytes = &raw[..nul];
    if !bytes.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Formato GPU recomendado para una textura DDS.
pub fn gpu_format(format: DdsFormat) -> &'static str {
    match format {
        DdsFormat::Bc1 => "BC1",
        DdsFormat::Bc2 => "BC2",
        DdsFormat::Bc3 => "BC3",
        DdsFormat::Bc4 => "BC4",
        DdsFormat::Bc5 => "BC5",
        DdsFormat::Bc7 => "BC7",
        DdsFormat::Uncompressed32 => "RGBA8",
        DdsFormat::Unknown(_) => "desconocido",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_windows_path() {
        assert_eq!(
            normalize_stem(r"Y:\SM2012\GameAssets\Art\Textures\SBox_WaterTowerA_D[Hi].dds"),
            "sbox_watertowera_d[hi]"
        );
    }

    #[test]
    fn classify_by_suffix() {
        assert_eq!(
            SlotKind::classify(&[4, 0, 0xff, 0x61], "SBox_WaterTowerA_D[Hi]"),
            SlotKind::Diffuse
        );
        assert_eq!(
            SlotKind::classify(&[3, 0, 0, 0], "SBox_WaterTowerA_N[Hi]"),
            SlotKind::Normal
        );
        assert_eq!(
            SlotKind::classify(&[0, 0, 0, 0], "Sbox_MetalBeamA_S[Hi]"),
            SlotKind::Specular
        );
    }
}
