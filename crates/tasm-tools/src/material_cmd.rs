use std::path::Path;

use anyhow::{bail, Context, Result};

use tasm_asset::dds;
use tasm_asset::material::MaterialSet;
use tasm_asset::mesh::RESOURCE_SIG;
use tasm_asset::pkz::PkzArchive;

const RESOURCE_DATA_HEADER: usize = 128;

fn load_stream(pkz: &Path) -> Result<Vec<u8>> {
    let archive = PkzArchive::open(pkz)?;
    let header = archive.header();
    archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", pkz.display()))
}

fn resource_payload(stream: &[u8], offset: usize) -> Option<&[u8]> {
    if stream.get(offset..offset + 8)? != RESOURCE_SIG.as_slice() {
        return None;
    }
    let size = u32::from_le_bytes(stream.get(offset + 8..offset + 12)?.try_into().ok()?) as usize;
    if size <= RESOURCE_DATA_HEADER {
        return None;
    }
    let data_start = offset.checked_add(12)?;
    let payload_start = data_start.checked_add(RESOURCE_DATA_HEADER)?;
    let end = data_start.checked_add(size)?;
    if end > stream.len() {
        return None;
    }
    stream.get(payload_start..end)
}

fn resource_name(stream: &[u8], offset: usize) -> Option<String> {
    let raw = stream.get(offset + 48..offset + 112)?;
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    if end == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&raw[..end]).into_owned())
}

fn select_offsets(stream: &[u8], name: Option<&str>, offset: Option<usize>) -> Vec<usize> {
    if let Some(offset) = offset {
        return if stream.get(offset..offset + 8) == Some(RESOURCE_SIG.as_slice()) {
            vec![offset]
        } else {
            Vec::new()
        };
    }
    let filter = name.map(str::to_ascii_lowercase);
    let mut offsets = Vec::new();
    let mut cursor = 0usize;
    while let Some(relative) = stream[cursor..]
        .windows(RESOURCE_SIG.len())
        .position(|window| window == RESOURCE_SIG)
    {
        let found = cursor + relative;
        let matches = filter.as_deref().is_none_or(|filter| {
            resource_name(stream, found)
                .map(|name| name.to_ascii_lowercase().contains(filter))
                .unwrap_or(false)
        });
        if matches {
            offsets.push(found);
        }
        cursor = found + RESOURCE_SIG.len();
    }
    offsets
}

/// Lista materiales y texturas resueltas de los recursos de un PKZ.
pub fn list(pkz: &Path, name: Option<&str>, offset: Option<usize>, limit: usize) -> Result<()> {
    if name.is_none() && offset.is_none() {
        bail!("indica --name o --offset para seleccionar un recurso");
    }
    let offset_filter = offset.is_some();
    let stream = load_stream(pkz)?;
    let mut offsets = select_offsets(&stream, name, offset);
    if offsets.is_empty() {
        println!("No se han encontrado recursos con los filtros indicados.");
        return Ok(());
    }
    if limit > 0 {
        offsets.truncate(limit);
    }

    let mut parsed = Vec::new();
    for offset in &offsets {
        let Some(payload) = resource_payload(&stream, *offset) else {
            if offset_filter {
                eprintln!("aviso: no se pudo leer el payload del recurso en {offset}");
            }
            continue;
        };
        let Some(set) = MaterialSet::parse(payload) else {
            if offset_filter {
                eprintln!("aviso: no se pudo parsear la cabecera del recurso en {offset}");
            }
            continue;
        };
        parsed.push((*offset, set));
    }
    if parsed.is_empty() {
        return Ok(());
    }

    let needs_textures = parsed
        .iter()
        .any(|(_, set)| set.materials.iter().any(|m| !m.slots.is_empty()));
    let textures = if needs_textures {
        dds::scan_textures(&stream)
    } else {
        Vec::new()
    };

    for (offset, set) in &parsed {
        let name = resource_name(&stream, *offset).unwrap_or_else(|| "<sin nombre>".to_string());
        println!(
            "\n=== {name} @{offset}  cabecera {} B, mid {}, {} materiales, {} bloques, {} draw calls",
            set.header.header_len,
            set.header.mid,
            set.materials.len(),
            set.header.geometry_count,
            set.header.draw_list.len()
        );
        if !set.header.draw_list.is_empty() {
            let draws: Vec<String> = set
                .header
                .draw_list
                .iter()
                .map(|call| {
                    if call.explicit_material {
                        format!("g{}:m{}*", call.geometry, call.material)
                    } else {
                        format!("g{}:m{}", call.geometry, call.material)
                    }
                })
                .collect();
            println!("  draw list: {}", draws.join(" "));
        }
        if !set.header.tail.is_empty() {
            println!("  cola: {:?}", set.header.tail);
        }
        for (index, material) in set.materials.iter().enumerate() {
            println!(
                "  [{index}] {}  (offset {})",
                material.name, material.record_offset
            );
            if material.slots.is_empty() {
                println!("      sin texturas");
            }
            for slot in &material.slots {
                let resolved = MaterialSet::resolve_texture(slot, &textures);
                match resolved {
                    Some(texture) => println!(
                        "      {:?} hash {:08x} -> {} @{} ({} {}x{} {:?})",
                        slot.kind,
                        slot.hash,
                        texture.name.as_deref().unwrap_or("<sin nombre>"),
                        texture.offset,
                        dds_format_name(texture.info.format),
                        texture.info.width,
                        texture.info.height,
                        slot.file_stem
                    ),
                    None => println!(
                        "      {:?} hash {:08x} -> sin resolver ({})",
                        slot.kind, slot.hash, slot.file_stem
                    ),
                }
            }
        }
        println!(
            "  geometria empieza en payload+{}",
            set.geometry_start
                .map(|value| value.to_string())
                .unwrap_or_else(|| "?".to_string())
        );
    }
    Ok(())
}

fn dds_format_name(format: dds::DdsFormat) -> &'static str {
    format.name()
}
