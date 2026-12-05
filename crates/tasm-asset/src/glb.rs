//! Exportador de **glTF 2.0 binario (`.glb`)**.
//!
//! Genera archivos `.glb` validos para Vista Previa, Xcode y Blender con:
//! * Esqueleto de huesos (`build_glb_skeleton`)
//! * Malla multi-material con posiciones, normales, UVs, primitivas por
//!   material, texturas difusas PNG embebidas y nodos del esqueleto
//!   (`build_glb_skinned`).

use std::fs;
use std::io::Cursor;
use std::path::Path;

use crate::skeleton::{identity_flat, Skeleton, SkinnedMesh};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const COMPONENT_FLOAT: u32 = 5126;
const COMPONENT_UINT: u32 = 5125;
const TARGET_ARRAY_BUFFER: u32 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;
const RESOURCE_0X26_SIG: [u8; 8] = [0x26, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00];

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn json_str(input: &str) -> String {
    format!("\"{}\"", json_escape(input))
}

fn normalize_tex_stem(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower
        .strip_suffix(".dds")
        .or_else(|| lower.strip_suffix(".tga"))
        .unwrap_or(&lower)
        .to_string()
}

/// Busca recursos de textura DDS en el flujo descomprimido y convierte a PNG
/// cada pista solicitada (coincidencia exacta normalizada primero).
pub fn extract_diffuse_pngs(
    stream: &[u8],
    stems: &[Option<&str>],
) -> Vec<Option<(String, Vec<u8>)>> {
    let mut candidates: Vec<(String, String, &[u8])> = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel) = stream.get(cursor..).and_then(|slice| {
        slice
            .windows(RESOURCE_0X26_SIG.len())
            .position(|w| w == RESOURCE_0X26_SIG)
    }) {
        let idx = cursor + rel;
        if idx + 128 > stream.len() {
            break;
        }
        let Ok(size_bytes) = stream[idx + 8..idx + 12].try_into() else {
            break;
        };
        let size = u32::from_le_bytes(size_bytes) as usize;
        let end = idx.saturating_add(12).saturating_add(size);
        if size <= 128 || end > stream.len() {
            cursor = idx + 4;
            continue;
        }
        let name_raw = &stream[idx + 48..idx + 112];
        let name_end = name_raw
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(name_raw.len());
        let name = String::from_utf8_lossy(&name_raw[..name_end])
            .trim()
            .to_string();
        let payload = &stream[idx + 12..end];
        if let Some(dds_rel) = payload.windows(4).position(|w| w == b"DDS ") {
            let norm = normalize_tex_stem(&name);
            candidates.push((name, norm, &payload[dds_rel..]));
        }
        cursor = idx + 12;
    }

    let mut decoded_cache: Vec<(String, String, Vec<u8>)> = Vec::new();
    let mut results = Vec::with_capacity(stems.len());

    for stem_opt in stems {
        let Some(stem) = stem_opt else {
            results.push(None);
            continue;
        };
        let wanted = normalize_tex_stem(stem);
        if let Some((_, name, png)) = decoded_cache.iter().find(|(k, _, _)| *k == wanted) {
            results.push(Some((name.clone(), png.clone())));
            continue;
        }
        let matched = candidates
            .iter()
            .find(|(_, norm, _)| *norm == wanted)
            .or_else(|| {
                candidates
                    .iter()
                    .find(|(_, norm, _)| norm.contains(&wanted))
            });
        if let Some((name, _, dds_bytes)) = matched {
            if let Some(png) = dds_bytes_to_png(dds_bytes) {
                decoded_cache.push((wanted, name.clone(), png.clone()));
                results.push(Some((name.clone(), png)));
                continue;
            }
        }
        results.push(None);
    }

    results
}

fn dds_bytes_to_png(dds_bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(dds_bytes, image::ImageFormat::Dds).ok()?;
    let mut png_bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .ok()?;
    Some(png_bytes)
}

/// Construye un GLB con solo el esqueleto.
pub fn build_glb_skeleton(skeleton: &Skeleton) -> Vec<u8> {
    let n = skeleton.bones.len();
    let identity = identity_flat();

    let mut bin = Vec::with_capacity(n * 64);
    for _ in 0..n {
        for value in identity {
            bin.extend_from_slice(&value.to_le_bytes());
        }
    }

    let json = build_json_skeleton(skeleton, n, bin.len());
    assemble_glb(json.into_bytes(), bin)
}

fn build_json_skeleton(skeleton: &Skeleton, n: usize, bin_len: usize) -> String {
    let mut s = String::new();
    s.push('{');
    s.push_str("\"asset\":{\"version\":\"2.0\",\"generator\":\"tasm-tools\"},");
    s.push_str("\"scene\":0,");
    s.push_str("\"scenes\":[{\"nodes\":[0]}],");

    let mut nodes = String::from("\"nodes\":[");
    let mut children = String::from("[");
    for i in 0..n {
        if i > 0 {
            children.push(',');
        }
        children.push_str(&(i + 1).to_string());
    }
    children.push(']');
    nodes.push_str(&format!(
        "{{\"name\":{},\"children\":{}}}",
        json_str(&skeleton.name),
        children
    ));
    for bone in &skeleton.bones {
        nodes.push_str(&format!(",{{\"name\":{}}}", json_str(&bone.name)));
    }
    nodes.push(']');
    s.push_str(&nodes);
    s.push(',');
    s.push_str(&format!("\"buffers\":[{{\"byteLength\":{bin_len}}}],"));
    s.push_str(&format!(
        "\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":{bin_len}}}],"
    ));
    s.push_str(&format!(
        "\"accessors\":[{{\"bufferView\":0,\"byteOffset\":0,\"componentType\":{COMPONENT_FLOAT},\"count\":{n},\"type\":\"MAT4\"}}],"
    ));
    let mut joints = String::from("[");
    for i in 0..n {
        if i > 0 {
            joints.push(',');
        }
        joints.push_str(&(i + 1).to_string());
    }
    joints.push(']');
    s.push_str(&format!(
        "\"skins\":[{{\"inverseBindMatrices\":0,\"skeleton\":1,\"joints\":{joints}}}]"
    ));
    s.push('}');
    s
}

/// Construye un GLB multi-material con malla, texturas difusas PNG embebidas y
/// nodos de esqueleto opcionales.
pub fn build_glb_skinned(
    skeleton: Option<&Skeleton>,
    mesh: &SkinnedMesh,
    material_pngs: &[Option<&[u8]>],
) -> Vec<u8> {
    let mut pos_bytes = Vec::with_capacity(mesh.vertices.len() * 12);
    let mut norm_bytes = Vec::with_capacity(mesh.vertices.len() * 12);
    let mut uv_bytes = Vec::with_capacity(mesh.vertices.len() * 8);
    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];

    for v in &mesh.vertices {
        let pos = [
            if v.position[0].is_finite() {
                v.position[0]
            } else {
                0.0
            },
            if v.position[1].is_finite() {
                v.position[1]
            } else {
                0.0
            },
            if v.position[2].is_finite() {
                v.position[2]
            } else {
                0.0
            },
        ];
        for i in 0..3 {
            min_p[i] = min_p[i].min(pos[i]);
            max_p[i] = max_p[i].max(pos[i]);
            pos_bytes.extend_from_slice(&pos[i].to_le_bytes());
        }
        for c in v.normal {
            let val = if c.is_finite() { c } else { 0.0 };
            norm_bytes.extend_from_slice(&val.to_le_bytes());
        }
        for c in v.uv {
            let val = if c.is_finite() { c } else { 0.0 };
            uv_bytes.extend_from_slice(&val.to_le_bytes());
        }
    }
    if mesh.vertices.is_empty() {
        min_p = [0.0; 3];
        max_p = [0.0; 3];
    }

    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();

    let mut push_view = |data: &[u8], target: Option<u32>| -> usize {
        let offset = bin.len();
        bin.extend_from_slice(data);
        pad_to_4(&mut bin, 0);
        let target_str = match target {
            Some(t) => format!(",\"target\":{t}"),
            None => String::new(),
        };
        views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{offset},\"byteLength\":{}{target_str}}}",
            data.len()
        ));
        views.len() - 1
    };

    let v_pos = push_view(&pos_bytes, Some(TARGET_ARRAY_BUFFER));
    let v_norm = push_view(&norm_bytes, Some(TARGET_ARRAY_BUFFER));
    let v_uv = push_view(&uv_bytes, Some(TARGET_ARRAY_BUFFER));

    accessors.push(format!(
        "{{\"bufferView\":{v_pos},\"componentType\":{COMPONENT_FLOAT},\"count\":{},\"type\":\"VEC3\",\"min\":[{},{},{}],\"max\":[{},{},{}]}}",
        mesh.vertices.len(),
        min_p[0],
        min_p[1],
        min_p[2],
        max_p[0],
        max_p[1],
        max_p[2]
    ));
    accessors.push(format!(
        "{{\"bufferView\":{v_norm},\"componentType\":{COMPONENT_FLOAT},\"count\":{},\"type\":\"VEC3\"}}",
        mesh.vertices.len()
    ));
    accessors.push(format!(
        "{{\"bufferView\":{v_uv},\"componentType\":{COMPONENT_FLOAT},\"count\":{},\"type\":\"VEC2\"}}",
        mesh.vertices.len()
    ));

    // Agrupar indices por material para crear primitivas limpias.
    let mut prim_groups: Vec<(usize, Vec<u32>)> = Vec::new();
    if mesh.submeshes.is_empty() {
        prim_groups.push((0, mesh.indices.clone()));
    } else {
        for sub in &mesh.submeshes {
            let Some(slice) = mesh
                .indices
                .get(sub.index_offset..sub.index_offset + sub.index_count)
            else {
                continue;
            };
            if let Some((_, list)) = prim_groups
                .iter_mut()
                .find(|(m, _)| *m == sub.material_index)
            {
                list.extend_from_slice(slice);
            } else {
                prim_groups.push((sub.material_index, slice.to_vec()));
            }
        }
    }

    let mat_count = mesh.materials.len().max(1);
    let mut images_json = Vec::new();
    let mut textures_json = Vec::new();
    let mut materials_json = Vec::new();
    let mut embedded_pngs: Vec<(&[u8], usize)> = Vec::new();

    for mat_idx in 0..mat_count {
        let mat_name = mesh
            .materials
            .get(mat_idx)
            .map(|m| m.name.as_str())
            .unwrap_or("default");
        let png_opt = material_pngs.get(mat_idx).copied().flatten();
        if let Some(png_bytes) = png_opt {
            let tex_idx = if let Some((_, existing_idx)) =
                embedded_pngs.iter().find(|(bytes, _)| *bytes == png_bytes)
            {
                *existing_idx
            } else {
                let img_view = push_view(png_bytes, None);
                let img_idx = images_json.len();
                images_json.push(format!(
                    "{{\"bufferView\":{img_view},\"mimeType\":\"image/png\"}}"
                ));
                let tex_idx = textures_json.len();
                textures_json.push(format!("{{\"sampler\":0,\"source\":{img_idx}}}"));
                embedded_pngs.push((png_bytes, tex_idx));
                tex_idx
            };
            materials_json.push(format!(
                "{{\"name\":{},\"doubleSided\":true,\"pbrMetallicRoughness\":{{\"baseColorTexture\":{{\"index\":{tex_idx}}},\"metallicFactor\":0.05,\"roughnessFactor\":0.65}}}}",
                json_str(mat_name)
            ));
        } else {
            materials_json.push(format!(
                "{{\"name\":{},\"doubleSided\":true,\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.78,0.78,0.78,1.0],\"metallicFactor\":0.05,\"roughnessFactor\":0.65}}}}",
                json_str(mat_name)
            ));
        }
    }

    let mut primitives_json = Vec::new();
    for (mat_idx, idx_list) in &prim_groups {
        if idx_list.is_empty() {
            continue;
        }
        let mut idx_bytes = Vec::with_capacity(idx_list.len() * 4);
        for &idx in idx_list {
            idx_bytes.extend_from_slice(&idx.to_le_bytes());
        }
        let v_idx = push_view(&idx_bytes, Some(TARGET_ELEMENT_ARRAY_BUFFER));
        let acc_idx = accessors.len();
        accessors.push(format!(
            "{{\"bufferView\":{v_idx},\"componentType\":{COMPONENT_UINT},\"count\":{},\"type\":\"SCALAR\"}}",
            idx_list.len()
        ));
        let clamped_mat = (*mat_idx).min(mat_count - 1);
        primitives_json.push(format!(
            "{{\"attributes\":{{\"POSITION\":0,\"NORMAL\":1,\"TEXCOORD_0\":2}},\"indices\":{acc_idx},\"material\":{clamped_mat}}}"
        ));
    }

    let mut nodes = vec![format!("{{\"mesh\":0,\"name\":{}}}", json_str(&mesh.name))];
    let mut scene_nodes = vec![0usize];
    if let Some(skel) = skeleton {
        let root_idx = nodes.len();
        scene_nodes.push(root_idx);
        let mut children = Vec::with_capacity(skel.bones.len());
        for i in 0..skel.bones.len() {
            children.push((root_idx + 1 + i).to_string());
        }
        nodes.push(format!(
            "{{\"name\":{},\"children\":[{}]}}",
            json_str(&skel.name),
            children.join(",")
        ));
        for bone in &skel.bones {
            nodes.push(format!("{{\"name\":{}}}", json_str(&bone.name)));
        }
    }

    let scene_nodes_str = scene_nodes
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");

    let tex_sections = if images_json.is_empty() {
        String::new()
    } else {
        format!(
            ",\"images\":[{}],\"samplers\":[{{\"magFilter\":9729,\"minFilter\":9987,\"wrapS\":10497,\"wrapT\":10497}}],\"textures\":[{}]",
            images_json.join(","),
            textures_json.join(",")
        )
    };

    let json = format!(
        concat!(
            "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"tasm-tools\"}},",
            "\"scene\":0,\"scenes\":[{{\"nodes\":[{scene_nodes}]}}],",
            "\"nodes\":[{nodes}],",
            "\"meshes\":[{{\"name\":{mesh_name},\"primitives\":[{prims}]}}],",
            "\"materials\":[{materials}]{tex_sections},",
            "\"buffers\":[{{\"byteLength\":{bin_len}}}],",
            "\"bufferViews\":[{views}],",
            "\"accessors\":[{accessors}]}}"
        ),
        scene_nodes = scene_nodes_str,
        nodes = nodes.join(","),
        mesh_name = json_str(&mesh.name),
        prims = primitives_json.join(","),
        materials = materials_json.join(","),
        tex_sections = tex_sections,
        bin_len = bin.len(),
        views = views.join(","),
        accessors = accessors.join(","),
    );

    assemble_glb(json.into_bytes(), bin)
}

fn assemble_glb(mut json: Vec<u8>, mut bin: Vec<u8>) -> Vec<u8> {
    pad_to_4(&mut json, b' ');
    pad_to_4(&mut bin, 0);
    let json_len = json.len() as u32;
    let bin_len = bin.len() as u32;
    let total = 12 + 8 + json.len() + 8 + bin.len();

    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&GLB_VERSION.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&json_len.to_le_bytes());
    out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&bin_len.to_le_bytes());
    out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

fn pad_to_4(data: &mut Vec<u8>, pad: u8) {
    while !data.len().is_multiple_of(4) {
        data.push(pad);
    }
}

/// Escribe un GLB con el esqueleto a `path`.
pub fn write_glb_skeleton(skeleton: &Skeleton, path: &Path) -> std::io::Result<()> {
    let bytes = build_glb_skeleton(skeleton);
    write_bytes(path, &bytes)
}

/// Escribe un GLB multi-material completo a `path`.
pub fn write_glb_skinned(
    skeleton: Option<&Skeleton>,
    mesh: &SkinnedMesh,
    material_pngs: &[Option<&[u8]>],
    path: &Path,
) -> std::io::Result<()> {
    let bytes = build_glb_skinned(skeleton, mesh, material_pngs);
    write_bytes(path, &bytes)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{
        scan_skeletons, Bone, SkinnedMaterial, SkinnedSubmesh, SkinnedVertex, IDENTITY_MAT4,
    };

    #[test]
    fn produces_valid_glb_skeleton() {
        let skeleton = Skeleton {
            name: "Char_Spiderman".to_string(),
            bones: vec![
                Bone {
                    name: "Char_Spiderman".to_string(),
                    parent_index: -1,
                    bind_pose: IDENTITY_MAT4,
                },
                Bone {
                    name: "Bone_Hips".to_string(),
                    parent_index: -1,
                    bind_pose: IDENTITY_MAT4,
                },
            ],
            name_table_offset: 0,
            tail_block_offset: None,
        };
        let glb = build_glb_skeleton(&skeleton);
        assert_eq!(&glb[0..4], &GLB_MAGIC.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes(glb[4..8].try_into().unwrap()),
            GLB_VERSION
        );
        let total = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(total, glb.len());
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(
            u32::from_le_bytes(glb[16..20].try_into().unwrap()),
            CHUNK_JSON
        );
        let json = String::from_utf8_lossy(&glb[20..20 + json_len]).into_owned();
        assert!(json.contains("\"asset\""));
        assert!(json.contains("\"skins\""));
        assert!(json.contains("\"joints\""));
        assert!(json.contains("Char_Spiderman"));
        let bin_off = 20 + json_len;
        let bin_len = u32::from_le_bytes(glb[bin_off..bin_off + 4].try_into().unwrap()) as usize;
        assert_eq!(
            u32::from_le_bytes(glb[bin_off + 4..bin_off + 8].try_into().unwrap()),
            CHUNK_BIN
        );
        assert!(bin_len.is_multiple_of(4));
    }

    #[test]
    fn produces_valid_glb_skinned_mesh() {
        let mesh = SkinnedMesh {
            name: "SpidermanClassic[Hi]".to_string(),
            vertices: vec![
                SkinnedVertex {
                    position: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [0.0, 0.0],
                    bone_indices: [0; 4],
                    bone_weights: [1.0, 0.0, 0.0, 0.0],
                },
                SkinnedVertex {
                    position: [1.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [1.0, 0.0],
                    bone_indices: [0; 4],
                    bone_weights: [1.0, 0.0, 0.0, 0.0],
                },
                SkinnedVertex {
                    position: [0.0, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                    uv: [0.0, 1.0],
                    bone_indices: [0; 4],
                    bone_weights: [1.0, 0.0, 0.0, 0.0],
                },
            ],
            indices: vec![0, 1, 2],
            materials: vec![SkinnedMaterial {
                name: "SMClassic_Main".to_string(),
                diffuse_stem: Some("SpiderMan2012Classic_D[Hi]".to_string()),
            }],
            submeshes: vec![SkinnedSubmesh {
                material_index: 0,
                index_offset: 0,
                index_count: 3,
            }],
            bone_indices_u8: true,
            skeleton_name: Some("Char_Spiderman".to_string()),
            source_offset: 0,
        };
        let fake_png: &[u8] = &[0x89, 0x50, 0x4E, 0x47];
        let glb = build_glb_skinned(None, &mesh, &[Some(fake_png)]);
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json = String::from_utf8_lossy(&glb[20..20 + json_len]);
        assert!(json.contains("\"meshes\""));
        assert!(json.contains("\"TEXCOORD_0\""));
        assert!(json.contains("\"images\""));
    }

    #[test]
    fn scan_skeletons_smoke() {
        let skels = scan_skeletons(&[]);
        assert!(skels.is_empty());
    }
}
