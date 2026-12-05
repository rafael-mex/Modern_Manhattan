//! Localizacion y exportacion de mallas estaticas embebidas.
//!
//! Las mallas viajan dentro de registros de recurso serializados cuyo magic es
//! `26 00 00 00 01 00 01 00`. El nombre del recurso esta en `+48` (64 bytes) y
//! el cuerpo serializado empieza en `+12`; tras una cabecera compartida de 128
//! bytes comienza el *payload* especifico del recurso.
//!
//! Dentro del payload los bloques de geometria se reconocen por:
//!
//! ```text
//! class  u32  0x139D
//! marker u32  0x00010001
//! size   u32  bytes que siguen
//! data[size]
//! ```
//!
//! En `d = inicio + 12`:
//!
//! ```text
//! d+12  u32  (stride << 16) | idx_count
//! d+16  u32  (vertex_count << 16) | extra
//! d+28  u32  idx_bytes
//! d+36  u16[idx_bytes / 2]  indices
//! ...   u32 stream_count (=1), u32 vertex_bytes, vertices
//! ```
//!
//! El buffer de vertices mide exactamente `vertex_count * stride`, pero no es
//! un array rigido: entre algunos vertices aparecen de 1 a 5 bytes insertados y
//! el ultimo vertice queda recortado por la suma de esas inserciones. Por eso
//! el buffer se recorre con un *walker* que se re-sincroniza validando la
//! estructura de varios vertices consecutivos y la continuidad de la posicion.
//! Los indices forman un **triangle strip** continuo (cada triangulo comparte
//! una arista con el anterior). Los layouts de atributos observados se resumen
//! en [`VertexLayout`].

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::error::Result;

/// Magic de un registro de recurso serializado.
pub const RESOURCE_SIG: [u8; 8] = [0x26, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00];
/// Clase de los bloques de geometria.
pub const GEOMETRY_CLASS: u32 = 0x139D;
/// Marcador que sigue a la clase de geometria.
pub const GEOMETRY_MARKER: [u8; 4] = [0x01, 0x00, 0x01, 0x00];
/// Cabecera comun dentro de cada recurso serializado.
pub const RESOURCE_DATA_HEADER: usize = 128;
/// Stride maximo aceptado por el validador.
const MAX_STRIDE: usize = 256;
/// Recorte maximo tolerado al final del ultimo bloque de geometria.
const MAX_END_TRUNCATION: usize = 64;

/// Caja envolvente de una malla.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        }
    }
}

impl Bounds {
    /// Incluye un punto en la caja.
    pub fn include(&mut self, point: [f32; 3]) {
        for ((min, max), value) in self.min.iter_mut().zip(self.max.iter_mut()).zip(point) {
            *min = min.min(value);
            *max = max.max(value);
        }
    }

    /// `true` si se acumulo al menos un punto finito.
    pub fn is_valid(&self) -> bool {
        (0..3).all(|axis| self.min[axis] <= self.max[axis])
    }

    /// Dimensiones de la caja.
    pub fn size(&self) -> [f32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }
}

/// Ubicacion ligera de una malla dentro del flujo logico.
///
/// No contiene los vertices: sirve para listar y para decidir que mallas
/// exportar antes de reservar memoria.
#[derive(Debug, Clone)]
pub struct MeshLocation {
    /// Offset logico del recurso `0x26` que contiene la malla.
    pub resource_offset: usize,
    /// Nombre del recurso (normalizado).
    pub resource_name: String,
    /// Offset del bloque `0x139D` dentro del payload del recurso.
    pub record_offset: usize,
    /// Bytes por vertice.
    pub stride: usize,
    /// Numero de vertices declarado.
    pub vertex_count: usize,
    /// Numero de indices (pares de bytes).
    pub index_count: usize,
    /// Caja envolvente calculada sobre las posiciones.
    pub bounds: Bounds,
    /// Offset del payload (`data[128..]`) dentro del flujo logico.
    pub payload_base: usize,
    /// Longitud del payload.
    pub payload_len: usize,
}

impl MeshLocation {
    /// Numero de triangulos validos que produce el strip.
    pub fn triangle_count(&self) -> usize {
        self.index_count.saturating_sub(2)
    }

    /// Payload del recurso que contiene esta malla.
    pub fn payload<'a>(&self, stream: &'a [u8]) -> Option<&'a [u8]> {
        stream.get(self.payload_base..self.payload_base.checked_add(self.payload_len)?)
    }

    /// Etiqueta compacta para listados.
    pub fn label(&self) -> String {
        format!(
            "{} [stride {}, {} vtx, {} idx]",
            self.resource_name, self.stride, self.vertex_count, self.index_count
        )
    }
}

/// Malla ya decodificada.
#[derive(Debug, Clone)]
pub struct Mesh {
    pub resource_offset: usize,
    pub resource_name: String,
    pub record_offset: usize,
    pub stride: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub has_normals: bool,
    pub has_uvs: bool,
    pub bounds: Bounds,
}

impl Mesh {
    /// Numero de vertices.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Numero de triangulos.
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
}

#[derive(Debug, Clone, Copy)]
struct VertexLayout {
    normal_offset: Option<usize>,
    uv_offset: Option<usize>,
}

impl VertexLayout {
    fn for_stride(stride: usize) -> Self {
        let normal_offset = if stride >= 24 { Some(12) } else { None };
        let uv_offset = match stride {
            // pos(12) + normal(12) + uv(4)
            28 => Some(24),
            // pos + normal + color(4) + uv(4)
            32 | 36 => Some(28),
            // pos + normal + tangent(12) + tanw(4) + uv(4)[+ uv2 ...]
            44 | 48 | 52 | 56 | 60 | 64 => Some(40),
            _ => None,
        }
        .filter(|offset| offset + 4 <= stride);
        Self {
            normal_offset,
            uv_offset,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct GeometryHeader {
    record_offset: usize,
    end: usize,
    stride: usize,
    vertex_count: usize,
    index_count: usize,
    index_offset: usize,
    vertex_offset: usize,
    layout: VertexLayout,
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn f32_at(data: &[u8], offset: usize) -> Option<f32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(f32::from_le_bytes(bytes.try_into().ok()?))
}

fn vertex_at(data: &[u8], offset: usize) -> Option<[f32; 3]> {
    Some([
        f32_at(data, offset)?,
        f32_at(data, offset + 4)?,
        f32_at(data, offset + 8)?,
    ])
}

/// Coordenada maxima considerada plausible para una posicion.
const MAX_COORD: f32 = 1.0e5;
/// Distancia maxima que se escanea al re-sincronizar un vertice.
const MAX_RESYNC: usize = 256;
/// Vertices que se miran por delante para puntuar una re-sincronizacion.
const LOOKAHEAD: usize = 8;
/// Puntuacion normalizada minima para aceptar un desplazamiento.
const MIN_SCORE: f32 = 0.75;
/// Factor por el que un salto debe superar a la alternativa mas cercana para
/// que se prefiera esta ultima. Los desalineamientos reales saltan cientos de
/// unidades; las costuras legitimas, solo unos pocos bytes.
const POSITION_RATIO: f32 = 16.0;

fn plausible_position(data: &[u8], offset: usize) -> bool {
    match vertex_at(data, offset) {
        Some(point) => point
            .iter()
            .all(|value| value.is_finite() && value.abs() < MAX_COORD),
        None => false,
    }
}

/// `true` si el vector de tres `f32` en `offset` es unitario.
fn unit_vector(data: &[u8], offset: usize) -> bool {
    let Some(vector) = vertex_at(data, offset) else {
        return false;
    };
    if !vector.iter().all(|value| value.is_finite()) {
        return false;
    }
    let length = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    (0.9..1.1).contains(&length)
}

/// Comprueba si el vertice tiene al menos un atributo direccional coherente.
///
/// No todos los vertices traen normal, tangente y signo de tangente; algunos
/// pueden tener uno de ellos a cero. Basta con que uno sea unitario.
fn orientation_valid(data: &[u8], offset: usize, stride: usize) -> bool {
    if stride >= 24 && unit_vector(data, offset + 12) {
        return true;
    }
    if stride >= 44 && unit_vector(data, offset + 24) {
        return true;
    }
    if stride >= 44 {
        if let Some(weight) = f32_at(data, offset + 36) {
            if weight.is_finite() && (0.9..1.1).contains(&weight.abs()) {
                return true;
            }
        }
    }
    false
}

fn structurally_valid(data: &[u8], offset: usize, stride: usize) -> bool {
    plausible_position(data, offset) && orientation_valid(data, offset, stride)
}

/// Distancia euclidea entre dos posiciones finitas.
fn position_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Un vertice es aceptable si su estructura es valida o si es un vertice
/// neutro (sin atributos direccionales) seguido de uno valido.
fn slot_acceptable(data: &[u8], offset: usize, stride: usize, end: usize) -> bool {
    if !plausible_position(data, offset) {
        return false;
    }
    if structurally_valid(data, offset, stride) {
        return true;
    }
    offset + stride <= end && structurally_valid(data, offset + stride, stride)
}

/// Puntua un candidato mirando varios vertices consecutivos.
fn lookahead_score(data: &[u8], offset: usize, stride: usize, end: usize) -> f32 {
    let mut score = 0.0f32;
    let mut samples = 0usize;
    for step in 0..LOOKAHEAD {
        let Some(candidate) = offset.checked_add(step * stride) else {
            break;
        };
        if candidate + stride > end {
            break;
        }
        samples += 1;
        if structurally_valid(data, candidate, stride) {
            score += 1.0;
        } else if plausible_position(data, candidate) {
            score += 0.25;
        }
    }
    if samples == 0 {
        0.0
    } else {
        score / samples as f32
    }
}

/// Recorre el buffer de vertices y devuelve `(offset, bytes_disponibles)`.
///
/// El buffer no es un array rigido: en las costuras internas del flujo
/// aparecen bytes duplicados (normalmente 1-5, a veces mas) y, como el tamano
/// total sigue siendo `vertex_count * stride`, el ultimo vertice queda
/// recortado por la suma de esas inserciones. El walker se re-sincroniza
/// puntuando la estructura de varios vertices consecutivos y, entre los
/// candidatos casi empatados, prefiere el mas cercano a la posicion anterior:
/// asi no se deja seducir por un vertice aislado estructuralmente valido pero
/// geometricamente disparatado.
fn vertex_slots(
    data: &[u8],
    base: usize,
    end: usize,
    stride: usize,
    expected: usize,
) -> Vec<(usize, usize)> {
    let mut slots = Vec::with_capacity(expected.min(1 << 20));
    let mut position = base;
    let mut previous: Option<[f32; 3]> = None;
    while position + stride <= end && slots.len() < expected {
        if slot_acceptable(data, position, stride, end) {
            slots.push((position, stride));
            previous = vertex_at(data, position);
            position += stride;
            continue;
        }
        let limit = (end - position).saturating_sub(stride).min(MAX_RESYNC);
        if limit == 0 {
            break;
        }
        let mut candidates = Vec::with_capacity(limit);
        let mut best_score = -1.0f32;
        for delta in 1..=limit {
            let candidate = position + delta;
            let score = lookahead_score(data, candidate, stride, end);
            best_score = best_score.max(score);
            candidates.push((score, candidate));
        }
        if best_score < MIN_SCORE {
            break;
        }
        // Solo compiten los candidatos que empatan con el mejor. Por defecto
        // gana el salto mas corto (una insercion real mide pocos bytes); solo
        // se prefiere otro si el salto corto lleva a una posicion
        // desproporcionadamente lejana de la anterior y hay una alternativa
        // mucho mas cercana (un vertice basura desplazado).
        let pool: Vec<usize> = candidates
            .iter()
            .filter(|(score, _)| *score + 1.0e-6 >= best_score)
            .map(|(_, candidate)| *candidate)
            .collect();
        let mut chosen = pool.first().copied();
        if let (Some(prev), true) = (previous, pool.len() > 1) {
            let distances: Vec<(f32, usize)> = pool
                .iter()
                .filter_map(|candidate| {
                    let point = vertex_at(data, *candidate)?;
                    if !point.iter().all(|value| value.is_finite()) {
                        return None;
                    }
                    Some((position_distance(point, prev), *candidate))
                })
                .collect();
            if let Some((min_distance, nearest)) =
                distances.iter().copied().min_by(|a, b| a.0.total_cmp(&b.0))
            {
                let shortest = chosen
                    .and_then(|candidate| vertex_at(data, candidate))
                    .map(|point| position_distance(point, prev))
                    .unwrap_or(f32::INFINITY);
                if shortest > POSITION_RATIO * min_distance.max(1.0) {
                    chosen = Some(nearest);
                }
            }
        }
        match chosen {
            Some(candidate) => position = candidate,
            None => break,
        }
    }
    // Vertice final recortado por las inserciones acumuladas.
    if slots.len() < expected && position < end {
        let remaining = end - position;
        if remaining >= 12 && plausible_position(data, position) {
            slots.push((position, remaining));
        }
    }
    slots
}

fn parse_geometry_at(payload: &[u8], start: usize) -> Option<GeometryHeader> {
    if u32_at(payload, start)? != GEOMETRY_CLASS {
        return None;
    }
    if payload.get(start + 4..start + 8)? != GEOMETRY_MARKER.as_slice() {
        return None;
    }
    let size = u32_at(payload, start + 8)? as usize;
    let declared_end = start.checked_add(12)?.checked_add(size)?;
    // El ultimo bloque de algunos recursos declara hasta 5 bytes de mas. Se
    // tolera un recorte pequeno y se trabaja con el final disponible.
    if declared_end > payload.len() + MAX_END_TRUNCATION {
        return None;
    }
    let end = declared_end.min(payload.len());
    let data_start = start.checked_add(12)?;
    if data_start.checked_add(36)? > end {
        return None;
    }

    let packed = u32_at(payload, data_start + 12)?;
    let counts = u32_at(payload, data_start + 16)?;
    let stride = ((packed >> 16) & 0xFFFF) as usize;
    let vertex_count = ((counts >> 16) & 0xFFFF) as usize;
    let index_bytes = u32_at(payload, data_start + 28)? as usize;

    if !(8..=MAX_STRIDE).contains(&stride) || !stride.is_multiple_of(4) {
        return None;
    }
    if vertex_count < 3 || !index_bytes.is_multiple_of(2) {
        return None;
    }

    let index_offset = data_start.checked_add(36)?;
    let stream_descriptor = index_offset.checked_add(index_bytes)?;
    if stream_descriptor.checked_add(8)? > end {
        return None;
    }
    let vertex_offset = stream_descriptor + 8;
    let vertex_end = vertex_offset.checked_add(vertex_count.checked_mul(stride)?)?;
    if vertex_end > end + MAX_END_TRUNCATION {
        return None;
    }
    // El buffer debe ocupar practicamente todo el registro. Un resto mayor o
    // igual a un vertice delata un falso positivo.
    if vertex_end <= end && end - vertex_end >= stride {
        return None;
    }
    // Validacion barata: recuperar los primeros vertices (o todos si son
    // pocos). Los huecos reales son raros y el walker los sigue.
    let probe_limit = vertex_count.min(64);
    if vertex_slots(payload, vertex_offset, end, stride, probe_limit).len() < probe_limit {
        return None;
    }

    Some(GeometryHeader {
        record_offset: start,
        end,
        stride,
        vertex_count,
        index_count: index_bytes / 2,
        index_offset,
        vertex_offset,
        layout: VertexLayout::for_stride(stride),
    })
}

fn bounds_of(payload: &[u8], header: &GeometryHeader) -> Bounds {
    let mut bounds = Bounds::default();
    let slots = vertex_slots(
        payload,
        header.vertex_offset,
        header.end,
        header.stride,
        header.vertex_count,
    );
    for (offset, _) in slots {
        if let Some(point) = vertex_at(payload, offset) {
            if point.iter().all(|value| value.is_finite()) {
                bounds.include(point);
            }
        }
    }
    if bounds.is_valid() {
        bounds
    } else {
        Bounds {
            min: [0.0; 3],
            max: [0.0; 3],
        }
    }
}

/// Normaliza un nombre embebido: descarta prefijos binarios y caracteres no
/// imprimibles. Si no queda nada util devuelve `recurso_<offset>`.
pub fn clean_name(raw: &[u8], offset: usize) -> String {
    let mut run = 0usize;
    let mut start = 0usize;
    for (index, byte) in raw.iter().enumerate() {
        if *byte == 0 {
            break;
        }
        if byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-' {
            run += 1;
            if run >= 3 {
                start = index + 1 - run;
                break;
            }
        } else {
            run = 0;
        }
    }
    let tail = &raw[start..];
    let end = tail
        .iter()
        .position(|byte| {
            *byte == 0 || !(byte.is_ascii_graphic() || *byte == b' ' || *byte == b'\t')
        })
        .unwrap_or(tail.len());
    let name = String::from_utf8_lossy(&tail[..end]).trim().to_string();
    if name.is_empty() {
        format!("recurso_{offset:08x}")
    } else {
        name
    }
}

/// Convierte un nombre en un identificador seguro para el sistema de archivos.
pub fn safe_file_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
            out.push(character);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "mesh".to_string()
    } else {
        trimmed
    }
}

fn resource_locations(
    stream: &[u8],
    offset: usize,
    filter: Option<&str>,
) -> Option<Vec<MeshLocation>> {
    if stream.get(offset..offset + 8)? != RESOURCE_SIG.as_slice() {
        return None;
    }
    let size = u32_at(stream, offset + 8)? as usize;
    let data_start = offset.checked_add(12)?;
    let data_end = data_start.checked_add(size)?;
    if data_end > stream.len() || size <= RESOURCE_DATA_HEADER {
        return None;
    }

    let raw_name = stream.get(offset + 48..offset + 112)?;
    let resource_name = clean_name(raw_name, offset);
    if let Some(filter) = filter {
        if !resource_name
            .to_ascii_lowercase()
            .contains(&filter.to_ascii_lowercase())
        {
            return None;
        }
    }

    let payload_base = data_start + RESOURCE_DATA_HEADER;
    let payload = &stream[payload_base..data_end];
    let mut locations = Vec::new();
    let mut cursor = 0usize;
    while cursor + 12 <= payload.len() {
        // Los bloques no siempre estan alineados a 4 bytes, asi que se avanza
        // byte a byte (filtrando por el primer byte de la clase 0x139D).
        if payload[cursor] == GEOMETRY_CLASS as u8 {
            if let Some(header) = parse_geometry_at(payload, cursor) {
                locations.push(MeshLocation {
                    resource_offset: offset,
                    resource_name: resource_name.clone(),
                    record_offset: header.record_offset,
                    stride: header.stride,
                    vertex_count: header.vertex_count,
                    index_count: header.index_count,
                    bounds: bounds_of(payload, &header),
                    payload_base,
                    payload_len: payload.len(),
                });
            }
        }
        cursor += 1;
    }
    if locations.is_empty() {
        None
    } else {
        Some(locations)
    }
}

fn find_signature(haystack: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(RESOURCE_SIG.len())
        .position(|window| window == RESOURCE_SIG)
        .map(|relative| from + relative)
}

/// Recorre el flujo logico y devuelve las mallas localizadas.
pub fn scan_mesh_locations(stream: &[u8], name_filter: Option<&str>) -> Vec<MeshLocation> {
    let mut locations = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = find_signature(stream, cursor) {
        if let Some(mut found_locations) = resource_locations(stream, found, name_filter) {
            locations.append(&mut found_locations);
        }
        cursor = found + RESOURCE_SIG.len();
    }
    locations
}

/// Localiza las mallas de un recurso concreto por su offset logico.
pub fn scan_mesh_resource_at(stream: &[u8], offset: usize) -> Vec<MeshLocation> {
    resource_locations(stream, offset, None).unwrap_or_default()
}

/// Decodifica vertices, indices y triangulos de una malla localizada.
pub fn parse_mesh(stream: &[u8], location: &MeshLocation) -> Option<Mesh> {
    let payload =
        stream.get(location.payload_base..location.payload_base + location.payload_len)?;
    let header = parse_geometry_at(payload, location.record_offset)?;
    if header.vertex_count != location.vertex_count || header.stride != location.stride {
        return None;
    }

    let mut positions = Vec::with_capacity(header.vertex_count);
    let mut normals = Vec::with_capacity(header.vertex_count);
    let mut uvs = Vec::with_capacity(header.vertex_count);
    let mut bounds = Bounds::default();

    let slots = vertex_slots(
        payload,
        header.vertex_offset,
        header.end,
        header.stride,
        header.vertex_count,
    );
    if slots.len() < 3 {
        return None;
    }

    for (offset, available) in slots {
        let position = vertex_at(payload, offset)?;
        positions.push(position);
        if position.iter().all(|value| value.is_finite()) {
            bounds.include(position);
        }
        let normal = match header.layout.normal_offset {
            Some(normal_offset) if normal_offset + 12 <= available => {
                vertex_at(payload, offset + normal_offset).unwrap_or([0.0, 0.0, 1.0])
            }
            _ => [0.0, 0.0, 1.0],
        };
        normals.push(normal);
        let uv = match header.layout.uv_offset {
            Some(uv_offset) if uv_offset + 4 <= available => {
                let u = f32::from(u16_at(payload, offset + uv_offset)?) / 65535.0;
                let v = f32::from(u16_at(payload, offset + uv_offset + 2)?) / 65535.0;
                // Sin clamp: se conservan UVs > 1.0 (tiling); solo se
                // filtran NaN / infinitos.
                if u.is_finite() && v.is_finite() {
                    [u, v]
                } else {
                    [0.0, 0.0]
                }
            }
            _ => [0.0, 0.0],
        };
        uvs.push(uv);
    }

    let mut indices = Vec::with_capacity(header.index_count);
    for index in 0..header.index_count {
        indices.push(u32::from(u16_at(payload, header.index_offset + index * 2)?));
    }
    let mut triangles = build_strip_triangles(&indices, positions.len())
        .into_iter()
        .filter(|triangle| !is_degenerate(&positions, triangle))
        .collect::<Vec<_>>();
    if !triangles.is_empty() {
        let median_edge = median_edge_length(&triangles, &positions);
        triangles.retain(|triangle| !is_bridge(&positions, &bounds, triangle, median_edge));
    }

    if !bounds.is_valid() {
        bounds = Bounds {
            min: [0.0; 3],
            max: [0.0; 3],
        };
    }

    Some(Mesh {
        resource_offset: location.resource_offset,
        resource_name: location.resource_name.clone(),
        record_offset: location.record_offset,
        stride: header.stride,
        positions,
        normals,
        uvs,
        triangles,
        has_normals: header.layout.normal_offset.is_some(),
        has_uvs: header.layout.uv_offset.is_some(),
        bounds,
    })
}

/// Convierte un triangle strip en triangulos con winding consistente.
fn build_strip_triangles(indices: &[u32], vertex_count: usize) -> Vec<[u32; 3]> {
    let mut triangles = Vec::with_capacity(indices.len().saturating_sub(2));
    if indices.len() < 3 {
        return triangles;
    }
    let mut parity = false;
    for step in 0..=indices.len() - 3 {
        let a = indices[step];
        let mut b = indices[step + 1];
        let mut c = indices[step + 2];
        if a as usize >= vertex_count || b as usize >= vertex_count || c as usize >= vertex_count {
            continue;
        }
        if a == b || b == c || a == c {
            // Reinicio de sub-tira: la paridad de winding vuelve a partir de 0.
            parity = false;
            continue;
        }
        // Los triangulos impares del strip deben invertir su winding.
        if parity {
            std::mem::swap(&mut b, &mut c);
        }
        triangles.push([a, b, c]);
        parity = !parity;
    }
    triangles
}

/// `true` si el triangulo tiene area practicamente nula (costuras del strip).
fn is_degenerate(positions: &[[f32; 3]], triangle: &[u32; 3]) -> bool {
    let a = positions[triangle[0] as usize];
    let b = positions[triangle[1] as usize];
    let c = positions[triangle[2] as usize];
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    let length_sq = cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2];
    (length_sq as f64) <= 1.0e-20
}

/// Arista (distancia euclidea) entre dos vertices.
fn edge_length(positions: &[[f32; 3]], a: usize, b: usize) -> f32 {
    let pa = positions[a];
    let pb = positions[b];
    let dx = pa[0] - pb[0];
    let dy = pa[1] - pb[1];
    let dz = pa[2] - pb[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Arista mas larga de un triangulo.
fn triangle_max_edge(positions: &[[f32; 3]], triangle: &[u32; 3]) -> f32 {
    let a = triangle[0] as usize;
    let b = triangle[1] as usize;
    let c = triangle[2] as usize;
    let ab = edge_length(positions, a, b);
    let bc = edge_length(positions, b, c);
    let ac = edge_length(positions, a, c);
    ab.max(bc).max(ac)
}

/// Longitud mediana de las aristas de un conjunto de triangulos.
fn median_edge_length(triangles: &[[u32; 3]], positions: &[[f32; 3]]) -> f32 {
    let mut edges = Vec::new();
    for triangle in triangles {
        let a = triangle[0] as usize;
        let b = triangle[1] as usize;
        let c = triangle[2] as usize;
        edges.push(edge_length(positions, a, b));
        edges.push(edge_length(positions, b, c));
        edges.push(edge_length(positions, a, c));
    }
    if edges.is_empty() {
        return 0.0;
    }
    edges.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let n = edges.len();
    if n % 2 == 1 {
        edges[n / 2]
    } else {
        (edges[n / 2 - 1] + edges[n / 2]) / 2.0
    }
}

/// Diagonal de la caja envolvente de la malla.
fn bounds_diagonal(bounds: &Bounds) -> f32 {
    if !bounds.is_valid() {
        return 0.0;
    }
    let size = bounds.size();
    size[0].hypot(size[1]).hypot(size[2])
}

/// Factor por el que la arista mas larga de un triangulo valido puede superar a
/// la mediana de aristas antes de considerarse un triangulo puente.
const BRIDGE_FACTOR: f32 = 8.0;
/// Fraccion maxima de la diagonal del bounding box aceptada para un triangulo.
const BRIDGE_BBOX_RATIO: f32 = 0.35;

/// `true` si el triangulo pertenece a una sub-tira discontinua (puente).
///
/// Se descarta cualquier triangulo cuya arista mas larga supere `BRIDGE_FACTOR`
/// veces la mediana de aristas del strip, o el `BRIDGE_BBOX_RATIO` de la diagonal
/// del bounding box.
fn is_bridge(
    positions: &[[f32; 3]],
    bounds: &Bounds,
    triangle: &[u32; 3],
    median_edge: f32,
) -> bool {
    let max_edge = triangle_max_edge(positions, triangle);
    max_edge > BRIDGE_FACTOR * median_edge || max_edge > BRIDGE_BBOX_RATIO * bounds_diagonal(bounds)
}

/// Exporta una malla a formato Wavefront OBJ.
pub fn export_obj(mesh: &Mesh, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);

    let size = mesh.bounds.size();
    writeln!(
        writer,
        "# Exportado por tasm-tools (The Amazing Spider-Man 2012)"
    )?;
    writeln!(writer, "# recurso       : {}", mesh.resource_name)?;
    writeln!(writer, "# offset logico : {}", mesh.resource_offset)?;
    writeln!(writer, "# offset bloque : {}", mesh.record_offset)?;
    writeln!(writer, "# stride        : {}", mesh.stride)?;
    writeln!(
        writer,
        "# vertices      : {}  triangulos: {}",
        mesh.vertex_count(),
        mesh.triangle_count()
    )?;
    writeln!(
        writer,
        "# bbox          : ({:.3}, {:.3}, {:.3}) .. ({:.3}, {:.3}, {:.3})",
        mesh.bounds.min[0],
        mesh.bounds.min[1],
        mesh.bounds.min[2],
        mesh.bounds.max[0],
        mesh.bounds.max[1],
        mesh.bounds.max[2]
    )?;
    writeln!(
        writer,
        "# dimensiones   : {:.3} x {:.3} x {:.3}",
        size[0], size[1], size[2]
    )?;
    writeln!(writer, "o {}", safe_file_stem(&mesh.resource_name))?;

    for position in &mesh.positions {
        writeln!(
            writer,
            "v {:.6} {:.6} {:.6}",
            position[0], position[1], position[2]
        )?;
    }
    if mesh.has_uvs {
        for uv in &mesh.uvs {
            // OBJ usa el origen de coordenadas de textura en la esquina
            // inferior izquierda; el juego suele venir con V invertida.
            writeln!(writer, "vt {:.6} {:.6}", uv[0], 1.0 - uv[1])?;
        }
    }
    if mesh.has_normals {
        for normal in &mesh.normals {
            let length =
                (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
            if length > 1.0e-9 {
                writeln!(
                    writer,
                    "vn {:.6} {:.6} {:.6}",
                    normal[0] / length,
                    normal[1] / length,
                    normal[2] / length
                )?;
            } else {
                writeln!(writer, "vn 0.0 0.0 1.0")?;
            }
        }
    }

    for triangle in &mesh.triangles {
        let a = triangle[0] + 1;
        let b = triangle[1] + 1;
        let c = triangle[2] + 1;
        match (mesh.has_uvs, mesh.has_normals) {
            (true, true) => writeln!(writer, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?,
            (false, true) => writeln!(writer, "f {a}//{a} {b}//{b} {c}//{c}")?,
            (true, false) => writeln!(writer, "f {a}/{a} {b}/{b} {c}/{c}")?,
            (false, false) => writeln!(writer, "f {a} {b} {c}")?,
        }
    }
    writer.flush()?;
    Ok(())
}
