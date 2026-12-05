//! Esqueletos y mallas con *skinning* serializados dentro de los `.pkz`.

pub const BONE_RECORD_LEN: usize = 64;
pub const SKELETON_NAME_BLOCK: u32 = 0x038B;
pub const SKELETON_HEADER_BLOCK: u32 = 0x038A;
pub const SKELETON_TAIL_BLOCK: u32 = 0x139C;
pub const SKELETON_CLASS: u32 = 0xC81;
pub const SKELETON_ANIM_BLOCK: u32 = 0x1391;
pub const MARKER: u32 = 1;
pub const SPIDERMAN_SKELETON: &str = "Char_Spiderman";
pub const SPIDERMAN_BONE_COUNT: usize = 100;

const NAME_BLOCK_PATTERN: [u8; 8] = [0x8B, 0x03, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
const RESOURCE_HEADER_138E_SIG: [u8; 12] = [
    0x8E, 0x13, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x58, 0x00, 0x00, 0x00,
];
const SKINNED_GROUP_SIG: [u8; 8] = [0x25, 0x03, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00];
const MATERIAL_BLOCK_SIG: [u8; 8] = [0x24, 0x03, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00];
const SUBMESH_DESC_ID: u32 = 0x0327;
const INDEX_BUFFER_ID: u32 = 0x1389;
const VERTEX_BUFFER_ID: u32 = 0x1388;

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent_index: i32,
    pub bind_pose: [[f32; 4]; 4],
}

impl Bone {
    fn root(name: String) -> Self {
        Self {
            name,
            parent_index: -1,
            bind_pose: IDENTITY_MAT4,
        }
    }
}

pub const IDENTITY_MAT4: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneMatrix3x4(pub [f32; 12]);

impl BoneMatrix3x4 {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub name: String,
    pub bones: Vec<Bone>,
    pub name_table_offset: usize,
    pub tail_block_offset: Option<usize>,
}

impl Skeleton {
    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }
}

pub fn identity_flat() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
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

pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let frac = u32::from(bits & 0x03FF);
    let f32_bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let mut e = 127u32 - 14;
            let mut m = frac;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (frac << 13)
    } else {
        sign | ((exp + (127 - 15)) << 23) | (frac << 13)
    };
    f32::from_bits(f32_bits)
}

fn read_bone_name(data: &[u8], offset: usize) -> Option<String> {
    let raw = data.get(offset..offset.checked_add(BONE_RECORD_LEN)?)?;
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    let name = &raw[..end];
    if name.is_empty() || !name.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        return None;
    }
    Some(String::from_utf8_lossy(name).into_owned())
}

pub fn scan_skeletons(stream: &[u8]) -> Vec<Skeleton> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = find_pattern(stream, &NAME_BLOCK_PATTERN, cursor) {
        let len_offset = found + NAME_BLOCK_PATTERN.len();
        let Some(name_table_len) = u32_at(stream, len_offset) else {
            break;
        };
        let name_table_len = name_table_len as usize;
        let table_offset = len_offset + 4;
        if name_table_len == 0
            || !name_table_len.is_multiple_of(BONE_RECORD_LEN)
            || table_offset + name_table_len > stream.len()
        {
            cursor = found + 1;
            continue;
        }
        let bone_count = name_table_len / BONE_RECORD_LEN;
        let mut names = Vec::with_capacity(bone_count);
        let mut ok = true;
        for index in 0..bone_count {
            match read_bone_name(stream, table_offset + index * BONE_RECORD_LEN) {
                Some(name) => names.push(name),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && !names.is_empty() {
            let table_end = table_offset + name_table_len;
            let tail = find_pattern(stream, &tail_block_pattern(), table_end)
                .filter(|off| *off >= table_end && *off <= table_end + 16);
            let skeleton_name = names.first().cloned().unwrap_or_default();
            let bones = names.iter().map(|n| Bone::root(n.clone())).collect();
            out.push(Skeleton {
                name: skeleton_name,
                bones,
                name_table_offset: table_offset,
                tail_block_offset: tail,
            });
        }
        cursor = table_offset + name_table_len;
    }
    out
}

fn tail_block_pattern() -> [u8; 8] {
    let mut p = [0u8; 8];
    p[0..4].copy_from_slice(&SKELETON_TAIL_BLOCK.to_le_bytes());
    p[4..8].copy_from_slice(&MARKER.to_le_bytes());
    p
}

pub fn find_spiderman_skeleton(stream: &[u8]) -> Option<Skeleton> {
    let skeletons = scan_skeletons(stream);
    skeletons
        .iter()
        .find(|skel| skel.name == SPIDERMAN_SKELETON)
        .cloned()
        .or_else(|| skeletons.into_iter().next())
}

fn find_pattern(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|relative| from + relative)
}

fn rfind_pattern(haystack: &[u8], needle: &[u8], start: usize, end: usize) -> Option<usize> {
    let slice = haystack.get(start..end)?;
    slice
        .windows(needle.len())
        .rposition(|window| window == needle)
        .map(|relative| start + relative)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinnedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub bone_indices: [u8; 4],
    pub bone_weights: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinnedMaterial {
    pub name: String,
    pub diffuse_stem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinnedSubmesh {
    pub material_index: usize,
    pub index_offset: usize,
    pub index_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinnedMesh {
    pub name: String,
    pub vertices: Vec<SkinnedVertex>,
    pub indices: Vec<u32>,
    pub materials: Vec<SkinnedMaterial>,
    pub submeshes: Vec<SkinnedSubmesh>,
    pub bone_indices_u8: bool,
    pub skeleton_name: Option<String>,
    pub source_offset: usize,
}

impl SkinnedMesh {
    pub fn primary_diffuse_stem(&self) -> Option<&str> {
        if let Some(best) = self.submeshes.iter().max_by_key(|s| s.index_count) {
            if let Some(stem) = self
                .materials
                .get(best.material_index)
                .and_then(|m| m.diffuse_stem.as_deref())
            {
                return Some(stem);
            }
        }
        self.materials
            .iter()
            .find_map(|m| m.diffuse_stem.as_deref())
    }
}

#[derive(Debug, Clone, Copy)]
struct SubmeshDesc {
    vb_off: usize,
    stride: usize,
    flags: u32,
    vtx_cnt: usize,
    idx_start: usize,
    idx_cnt: usize,
    mat_idx: usize,
}

fn parse_submesh_descriptors(stream: &[u8], start: usize, end: usize) -> Vec<SubmeshDesc> {
    let mut out = Vec::new();
    let mut q = start;
    while q + 12 <= end {
        let Some(cid) = u32_at(stream, q) else { break };
        let Some(bsz) = u32_at(stream, q + 8) else {
            break;
        };
        let bsz = bsz as usize;
        if q + 12 + bsz > end {
            break;
        }
        if cid == SUBMESH_DESC_ID && bsz >= 52 {
            if let (
                Some(vb_off),
                Some(stride),
                Some(flags),
                Some(vtx_cnt),
                Some(idx_start),
                Some(idx_cnt),
            ) = (
                u32_at(stream, q + 16),
                u32_at(stream, q + 20),
                u32_at(stream, q + 24),
                u32_at(stream, q + 28),
                u32_at(stream, q + 32),
                u32_at(stream, q + 36),
            ) {
                let raw_mat = u32_at(stream, q + 60).unwrap_or(0);
                let stride = stride as usize;
                let vtx_cnt = vtx_cnt as usize;
                let idx_cnt = idx_cnt as usize;
                if (24..=128).contains(&stride) && vtx_cnt > 0 && idx_cnt >= 3 {
                    out.push(SubmeshDesc {
                        vb_off: vb_off as usize,
                        stride,
                        flags,
                        vtx_cnt,
                        idx_start: idx_start as usize,
                        idx_cnt,
                        mat_idx: (raw_mat & 0xFF) as usize,
                    });
                }
            }
        }
        q += 12 + bsz;
    }
    out
}

fn find_geometry_buffers(
    stream: &[u8],
    geom_start: usize,
    geom_end: usize,
) -> Option<(usize, usize, usize, usize)> {
    let mut q = geom_start;
    let mut idx_span: Option<(usize, usize)> = None;
    let mut vtx_span: Option<(usize, usize)> = None;
    while q + 12 <= geom_end {
        let cid = u32_at(stream, q)?;
        let bsz = u32_at(stream, q + 8)? as usize;
        if q + 12 + bsz > geom_end {
            break;
        }
        match cid {
            INDEX_BUFFER_ID => idx_span = Some((q + 12, bsz)),
            VERTEX_BUFFER_ID => vtx_span = Some((q + 12, bsz)),
            _ => {}
        }
        q += 12 + bsz;
    }
    let (idx_start, idx_bytes) = idx_span?;
    let (vtx_start, vtx_bytes) = vtx_span?;
    Some((idx_start, idx_bytes, vtx_start, vtx_bytes))
}

fn find_preceding_resource_header(
    stream: &[u8],
    win_start: usize,
    desc_pos: usize,
) -> Option<(usize, String)> {
    let pos = rfind_pattern(stream, &RESOURCE_HEADER_138E_SIG, win_start, desc_pos)?;
    let raw = stream.get(pos + 36..pos + 100)?;
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    let slice = &raw[..end];
    if slice.is_empty() || !slice.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return None;
    }
    Some((pos, String::from_utf8_lossy(slice).trim().to_string()))
}

fn extract_diffuse_stem_from_material(mat_bytes: &[u8]) -> Option<String> {
    let mut stems = Vec::new();
    let mut i = 0usize;
    while i + 4 <= mat_bytes.len() {
        let ext = &mat_bytes[i..i + 4];
        if ext.eq_ignore_ascii_case(b".dds") || ext.eq_ignore_ascii_case(b".tga") {
            let mut start = i;
            while start > 0 && (0x21..=0x7E).contains(&mat_bytes[start - 1]) {
                start -= 1;
            }
            if start < i {
                let raw = String::from_utf8_lossy(&mat_bytes[start..i]);
                let stem = raw
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&raw)
                    .trim()
                    .to_string();
                if !stem.is_empty() && !stems.contains(&stem) {
                    stems.push(stem);
                }
            }
            i += 4;
        } else {
            i += 1;
        }
    }

    let is_diffuse_stem = |stem: &str| -> bool {
        let lower = stem.to_ascii_lowercase();
        let base = lower
            .split_once('[')
            .map(|(head, _)| head)
            .unwrap_or(&lower)
            .trim_end_matches('_');
        base.ends_with("_d") || base.ends_with("_da")
    };

    if let Some(clean) = stems
        .iter()
        .find(|s| is_diffuse_stem(s) && !s.to_ascii_lowercase().contains("damaged"))
    {
        return Some(clean.clone());
    }
    stems.into_iter().find(|s| is_diffuse_stem(s))
}

fn parse_preceding_materials(
    stream: &[u8],
    search_start: usize,
    desc_pos: usize,
) -> Vec<SkinnedMaterial> {
    let mut materials = Vec::new();
    let mut cursor = search_start;
    while let Some(pos) = find_pattern(stream, &MATERIAL_BLOCK_SIG, cursor) {
        if pos >= desc_pos {
            break;
        }
        let Some(msz_u32) = u32_at(stream, pos + 8) else {
            break;
        };
        let end = pos
            .saturating_add(12)
            .saturating_add(msz_u32 as usize)
            .min(desc_pos);
        let mat_name = stream
            .get(pos + 60..pos + 124)
            .and_then(|raw| {
                let nul = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
                let slice = &raw[..nul];
                if slice.len() >= 2 && slice.iter().all(|b| (0x20..=0x7E).contains(b)) {
                    Some(String::from_utf8_lossy(slice).trim().to_string())
                } else {
                    None
                }
            })
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("mat_{}", materials.len()));

        let diffuse_stem = extract_diffuse_stem_from_material(&stream[pos..end]);
        materials.push(SkinnedMaterial {
            name: mat_name,
            diffuse_stem,
        });
        cursor = end.max(pos + 12);
    }
    materials
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn scan_skinned_meshes(stream: &[u8]) -> Vec<SkinnedMesh> {
    let mut results = Vec::new();
    let mut used_names: Vec<String> = Vec::new();
    let mut last_resource_name: Option<String> = None;
    let mut cursor = 0usize;
    let mut last_geom_end = 0usize;

    while let Some(desc_pos) = find_pattern(stream, &SKINNED_GROUP_SIG, cursor) {
        let Some(desc_size_u32) = u32_at(stream, desc_pos + 8) else {
            break;
        };
        let desc_size = desc_size_u32 as usize;
        let desc_end = desc_pos.saturating_add(12).saturating_add(desc_size);
        if !(32..=256 * 1024).contains(&desc_size) || desc_end > stream.len() {
            cursor = desc_pos + 8;
            continue;
        }

        let submesh_descs = parse_submesh_descriptors(stream, desc_pos + 12, desc_end);
        if submesh_descs.is_empty() {
            cursor = desc_pos + 8;
            continue;
        }

        let mut probe_from = desc_end;
        let mut found_geom: Option<(usize, usize, usize, usize, usize)> = None;
        for _ in 0..4 {
            let search_limit = probe_from.saturating_add(256).min(stream.len());
            let Some(gpos) = find_pattern(stream, &SKINNED_GROUP_SIG, probe_from)
                .filter(|off| *off < search_limit)
            else {
                break;
            };
            let Some(gsz) = u32_at(stream, gpos + 8) else {
                break;
            };
            let gend = gpos.saturating_add(12).saturating_add(gsz as usize);
            if gend > stream.len() {
                break;
            }
            if let Some((ist, ib, vst, vb)) = find_geometry_buffers(stream, gpos + 12, gend) {
                found_geom = Some((gend, ist, ib, vst, vb));
                break;
            }
            probe_from = gend;
        }
        let Some((geom_end, idx_data_start, idx_bytes, vbuf_start, vbuf_bytes)) = found_geom else {
            cursor = desc_end;
            continue;
        };

        let win_start = last_geom_end.max(desc_pos.saturating_sub(64 * 1024));
        let res_hdr = find_preceding_resource_header(stream, win_start, desc_pos);
        let mat_scan_start = res_hdr.as_ref().map(|(off, _)| *off).unwrap_or(win_start);
        let mut materials = parse_preceding_materials(stream, mat_scan_start, desc_pos);
        if materials.is_empty() {
            materials.push(SkinnedMaterial {
                name: "default".to_string(),
                diffuse_stem: None,
            });
        }

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut submeshes = Vec::new();
        let mut aligned_with = 0usize;
        let mut aligned_against = 0usize;

        for sm in &submesh_descs {
            let vb_end = sm
                .vb_off
                .saturating_add(sm.vtx_cnt.saturating_mul(sm.stride));
            let ib_end = sm.idx_start.saturating_add(sm.idx_cnt).saturating_mul(2);
            if vb_end > vbuf_bytes || ib_end > idx_bytes {
                continue;
            }
            let base_v = vertices.len() as u32;
            let mut local_verts = Vec::with_capacity(sm.vtx_cnt);

            for vi in 0..sm.vtx_cnt {
                let vo = vbuf_start + sm.vb_off + vi * sm.stride;
                let px = f32_at(stream, vo).unwrap_or(0.0);
                let py = f32_at(stream, vo + 4).unwrap_or(0.0);
                let pz = f32_at(stream, vo + 8).unwrap_or(0.0);
                let nx = f32_at(stream, vo + 12).unwrap_or(0.0);
                let ny = f32_at(stream, vo + 16).unwrap_or(1.0);
                let nz = f32_at(stream, vo + 20).unwrap_or(0.0);
                let tangent = if sm.stride >= 40 {
                    [
                        f32_at(stream, vo + 24).unwrap_or(1.0),
                        f32_at(stream, vo + 28).unwrap_or(0.0),
                        f32_at(stream, vo + 32).unwrap_or(0.0),
                        f32_at(stream, vo + 36).unwrap_or(1.0),
                    ]
                } else {
                    [1.0, 0.0, 0.0, 1.0]
                };
                let uv_off = if (sm.flags & 0x0010) != 0 { 44 } else { 40 };
                let (u, v) = if sm.stride >= uv_off + 4 {
                    let u_f = f16_to_f32(u16_at(stream, vo + uv_off).unwrap_or(0));
                    let v_f = f16_to_f32(u16_at(stream, vo + uv_off + 2).unwrap_or(0));
                    (
                        if u_f.is_finite() { u_f } else { 0.0 },
                        if v_f.is_finite() { v_f } else { 0.0 },
                    )
                } else {
                    (0.0, 0.0)
                };
                let (bone_indices, mut bone_weights) = if sm.stride >= 56 {
                    let bi = [
                        stream[vo + 48],
                        stream[vo + 49],
                        stream[vo + 50],
                        stream[vo + 51],
                    ];
                    let bw = [
                        f32::from(stream[vo + 52]) / 255.0,
                        f32::from(stream[vo + 53]) / 255.0,
                        f32::from(stream[vo + 54]) / 255.0,
                        f32::from(stream[vo + 55]) / 255.0,
                    ];
                    (bi, bw)
                } else if sm.stride >= 52 {
                    let bi = [
                        stream[vo + 44],
                        stream[vo + 45],
                        stream[vo + 46],
                        stream[vo + 47],
                    ];
                    let bw = [
                        f32::from(stream[vo + 48]) / 255.0,
                        f32::from(stream[vo + 49]) / 255.0,
                        f32::from(stream[vo + 50]) / 255.0,
                        f32::from(stream[vo + 51]) / 255.0,
                    ];
                    (bi, bw)
                } else {
                    ([0; 4], [1.0, 0.0, 0.0, 0.0])
                };
                let w_sum: f32 = bone_weights.iter().sum();
                if w_sum <= 1e-6 {
                    bone_weights = [1.0, 0.0, 0.0, 0.0];
                }
                local_verts.push(SkinnedVertex {
                    position: [px, py, pz],
                    normal: [nx, ny, nz],
                    tangent,
                    uv: [u, v],
                    bone_indices,
                    bone_weights,
                });
            }

            let sub_index_offset = indices.len();
            let strip_base = idx_data_start + sm.idx_start * 2;
            for k in 0..sm.idx_cnt.saturating_sub(2) {
                let a = usize::from(u16_at(stream, strip_base + k * 2).unwrap_or(0));
                let mut b = usize::from(u16_at(stream, strip_base + (k + 1) * 2).unwrap_or(0));
                let mut c = usize::from(u16_at(stream, strip_base + (k + 2) * 2).unwrap_or(0));
                if a == b || b == c || a == c {
                    continue;
                }
                if a >= local_verts.len() || b >= local_verts.len() || c >= local_verts.len() {
                    continue;
                }
                if !k.is_multiple_of(2) {
                    std::mem::swap(&mut b, &mut c);
                }
                let pa = local_verts[a].position;
                let pb = local_verts[b].position;
                let pc = local_verts[c].position;
                let fn_vec = cross(sub3(pb, pa), sub3(pc, pa));
                let na = local_verts[a].normal;
                let nb = local_verts[b].normal;
                let nc = local_verts[c].normal;
                let vn_sum = [
                    na[0] + nb[0] + nc[0],
                    na[1] + nb[1] + nc[1],
                    na[2] + nb[2] + nc[2],
                ];
                if dot3(fn_vec, vn_sum) >= 0.0 {
                    aligned_with += 1;
                } else {
                    aligned_against += 1;
                }
                indices.push(base_v + a as u32);
                indices.push(base_v + b as u32);
                indices.push(base_v + c as u32);
            }
            let sub_index_count = indices.len() - sub_index_offset;
            if sub_index_count >= 3 {
                let mat_idx = if sm.mat_idx < materials.len() {
                    sm.mat_idx
                } else {
                    0
                };
                submeshes.push(SkinnedSubmesh {
                    material_index: mat_idx,
                    index_offset: sub_index_offset,
                    index_count: sub_index_count,
                });
            }

            vertices.extend(local_verts);
        }

        if !vertices.is_empty() && indices.len() >= 3 {
            if aligned_against > aligned_with {
                for tri in indices.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }
            let raw_name = res_hdr
                .map(|(_, name)| name)
                .or_else(|| {
                    if desc_pos.saturating_sub(last_geom_end) < 4096 {
                        last_resource_name.clone()
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| format!("SkinnedMesh_{}", results.len()));
            last_resource_name = Some(raw_name.clone());

            let mut final_name = raw_name.clone();
            let mut suffix = 2usize;
            while used_names.contains(&final_name) {
                final_name = format!("{raw_name}_{suffix}");
                suffix += 1;
            }
            used_names.push(final_name.clone());

            results.push(SkinnedMesh {
                name: final_name,
                vertices,
                indices,
                materials,
                submeshes,
                bone_indices_u8: true,
                skeleton_name: Some(SPIDERMAN_SKELETON.to_string()),
                source_offset: desc_pos,
            });
        }

        last_geom_end = geom_end;
        cursor = geom_end;
    }

    results
}

pub fn skinned_to_submeshes(mesh: &SkinnedMesh) -> Vec<(usize, crate::mesh::Mesh)> {
    use crate::mesh::{Bounds, Mesh};

    if mesh.submeshes.is_empty() {
        return vec![(0, skinned_to_mesh(mesh))];
    }

    let mut groups: Vec<(usize, Vec<u32>)> = Vec::new();
    for sub in &mesh.submeshes {
        let Some(slice) = mesh
            .indices
            .get(sub.index_offset..sub.index_offset + sub.index_count)
        else {
            continue;
        };
        if let Some((_, list)) = groups.iter_mut().find(|(m, _)| *m == sub.material_index) {
            list.extend_from_slice(slice);
        } else {
            groups.push((sub.material_index, slice.to_vec()));
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    for (mat_idx, idx_list) in groups {
        let mut remap = vec![u32::MAX; mesh.vertices.len()];
        let mut bounds = Bounds::default();
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut triangles = Vec::new();

        for tri in idx_list.as_chunks::<3>().0 {
            let mut mapped = [0u32; 3];
            let mut valid = true;
            for (slot, &orig) in tri.iter().enumerate() {
                let orig_usize = orig as usize;
                let Some(v) = mesh.vertices.get(orig_usize) else {
                    valid = false;
                    break;
                };
                if remap[orig_usize] == u32::MAX {
                    let new_idx = positions.len() as u32;
                    remap[orig_usize] = new_idx;
                    if v.position.iter().all(|c| c.is_finite()) {
                        bounds.include(v.position);
                    }
                    positions.push(v.position);
                    normals.push(if v.normal.iter().all(|c| c.is_finite()) {
                        v.normal
                    } else {
                        [0.0, 0.0, 1.0]
                    });
                    uvs.push(if v.uv.iter().all(|c| c.is_finite()) {
                        v.uv
                    } else {
                        [0.0, 0.0]
                    });
                }
                mapped[slot] = remap[orig_usize];
            }
            if valid {
                triangles.push(mapped);
            }
        }

        if triangles.is_empty() {
            continue;
        }
        if !bounds.is_valid() {
            bounds = Bounds {
                min: [0.0; 3],
                max: [0.0; 3],
            };
        }
        out.push((
            mat_idx,
            Mesh {
                resource_offset: mesh.source_offset,
                resource_name: mesh.name.clone(),
                record_offset: mesh.source_offset,
                stride: 56,
                has_normals: true,
                has_uvs: true,
                bounds,
                positions,
                normals,
                uvs,
                triangles,
            },
        ));
    }

    out
}

pub fn skinned_to_mesh(mesh: &SkinnedMesh) -> crate::mesh::Mesh {
    use crate::mesh::{Bounds, Mesh};

    let mut bounds = Bounds::default();
    let mut positions = Vec::with_capacity(mesh.vertices.len());
    let mut normals = Vec::with_capacity(mesh.vertices.len());
    let mut uvs = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        if v.position.iter().all(|c| c.is_finite()) {
            bounds.include(v.position);
        }
        positions.push(v.position);
        normals.push(if v.normal.iter().all(|c| c.is_finite()) {
            v.normal
        } else {
            [0.0, 0.0, 1.0]
        });
        uvs.push(if v.uv.iter().all(|c| c.is_finite()) {
            v.uv
        } else {
            [0.0, 0.0]
        });
    }
    if !bounds.is_valid() {
        bounds = Bounds {
            min: [0.0; 3],
            max: [0.0; 3],
        };
    }

    let count = positions.len() as u32;
    let mut triangles = Vec::new();
    for window in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (window[0], window[1], window[2]);
        if a < count && b < count && c < count {
            triangles.push([a, b, c]);
        }
    }

    Mesh {
        resource_offset: mesh.source_offset,
        resource_name: mesh.name.clone(),
        record_offset: mesh.source_offset,
        stride: 56,
        has_normals: true,
        has_uvs: true,
        bounds,
        positions,
        normals,
        uvs,
        triangles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_fake_skeleton() -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&SKELETON_HEADER_BLOCK.to_le_bytes());
        buf.extend_from_slice(&MARKER.to_le_bytes());
        buf.extend_from_slice(&3u32.to_le_bytes());
        buf.extend_from_slice(&4u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&SKELETON_NAME_BLOCK.to_le_bytes());
        buf.extend_from_slice(&MARKER.to_le_bytes());
        let names = ["Char_Spiderman", "Bone_Hips", "Bone_Thigh_L", "Ctrl_Master"];
        buf.extend_from_slice(&((names.len() * BONE_RECORD_LEN) as u32).to_le_bytes());
        for name in names {
            let mut rec = [0u8; BONE_RECORD_LEN];
            rec[..name.len()].copy_from_slice(name.as_bytes());
            buf.extend_from_slice(&rec);
        }
        buf.extend_from_slice(&SKELETON_TAIL_BLOCK.to_le_bytes());
        buf.extend_from_slice(&MARKER.to_le_bytes());
        buf.extend_from_slice(&8u32.to_le_bytes());
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf
    }

    #[test]
    fn parses_synthetic_skeleton() {
        let buf = build_fake_skeleton();
        let skels = scan_skeletons(&buf);
        assert_eq!(skels.len(), 1);
        let skel = &skels[0];
        assert_eq!(skel.name, "Char_Spiderman");
        assert_eq!(skel.bone_count(), 4);
        assert_eq!(skel.bones[0].name, "Char_Spiderman");
        assert_eq!(skel.bones[1].name, "Bone_Hips");
        assert_eq!(skel.bones[2].name, "Bone_Thigh_L");
        assert_eq!(skel.bones[3].name, "Ctrl_Master");
        assert_eq!(skel.bones[0].bind_pose, IDENTITY_MAT4);
        assert_eq!(skel.bones[0].parent_index, -1);
        assert!(skel.tail_block_offset.is_some());
    }

    #[test]
    fn identity_3x4() {
        assert_eq!(BoneMatrix3x4::IDENTITY.0[0], 1.0);
        assert_eq!(BoneMatrix3x4::IDENTITY.0[5], 1.0);
        assert_eq!(BoneMatrix3x4::IDENTITY.0[10], 1.0);
    }

    #[test]
    fn decodes_f16_uv() {
        assert!((f16_to_f32(0x3C00) - 1.0).abs() < 1e-6);
        assert!((f16_to_f32(0x3800) - 0.5).abs() < 1e-6);
        assert_eq!(f16_to_f32(0x0000), 0.0);
    }

    #[test]
    fn picks_undamaged_diffuse_from_material_bytes() {
        let sample = b"Spiderman_Main\0Y:\\Art\\SpiderMan2012_D[Hi].dds\0Y:\\Art\\Spiderman2012Damaged_D[Hi].dds\0Y:\\Art\\Spiderman2012_N[Hi].dds\0";
        assert_eq!(
            extract_diffuse_stem_from_material(sample).as_deref(),
            Some("SpiderMan2012_D[Hi]")
        );
    }
}
