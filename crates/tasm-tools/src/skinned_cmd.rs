//! Comando `export-skinned`.
//!
//! Exporta a **glTF 2.0 binario (`.glb`)** una malla con *skinning*
//! (`0x0325`/`0x0327`/`0x1389`/`0x1388`), sus texturas difusas por material
//! embebidas en PNG y los nodos del esqueleto (`Char_Spiderman`, 100 huesos).

use std::path::Path;

use anyhow::{Context, Result};

use tasm_asset::glb;
use tasm_asset::pkz::PkzArchive;
use tasm_asset::skeleton::{self, SkinnedMesh};

fn load_stream(pkz: &Path) -> Result<Vec<u8>> {
    let archive = PkzArchive::open(pkz)?;
    let header = archive.header();
    archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", pkz.display()))
}

pub fn run(pkz: &Path, name: Option<&str>, offset: Option<usize>, out: &Path) -> Result<()> {
    let stream = load_stream(pkz)?;
    let skeleton = skeleton::find_spiderman_skeleton(&stream);
    let skinned = skeleton::scan_skinned_meshes(&stream);

    if let Some(skel) = &skeleton {
        println!(
            "esqueleto: {} ({} huesos)  name_table_offset={}  tail_0x139C={}",
            skel.name,
            skel.bone_count(),
            skel.name_table_offset,
            skel.tail_block_offset
                .map(|off| off.to_string())
                .unwrap_or_else(|| "?".to_string())
        );
    }

    println!("mallas con skinning detectadas: {}", skinned.len());
    for (idx, m) in skinned.iter().enumerate() {
        println!(
            "  [{idx:02}] {} @{} ({} vtx, {} tris, {} mat, tex={})",
            m.name,
            m.source_offset,
            m.vertices.len(),
            m.indices.len() / 3,
            m.materials.len(),
            m.primary_diffuse_stem().unwrap_or("-")
        );
    }

    if let Some(chosen) = pick_mesh(&skinned, name, offset) {
        let stems: Vec<Option<&str>> = chosen
            .materials
            .iter()
            .map(|m| m.diffuse_stem.as_deref())
            .collect();
        let decoded = glb::extract_diffuse_pngs(&stream, &stems);
        let png_refs: Vec<Option<&[u8]>> = decoded
            .iter()
            .map(|opt| opt.as_ref().map(|(_, bytes)| bytes.as_slice()))
            .collect();

        glb::write_glb_skinned(skeleton.as_ref(), chosen, &png_refs, out)
            .with_context(|| format!("escribiendo {}", out.display()))?;

        let file_len = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
        println!(
            "exportado: {} ({} vertices, {} triangulos, {} materiales)",
            chosen.name,
            chosen.vertices.len(),
            chosen.indices.len() / 3,
            chosen.materials.len()
        );
        for (mi, item) in decoded.iter().enumerate() {
            let mat_name = chosen
                .materials
                .get(mi)
                .map(|m| m.name.as_str())
                .unwrap_or("?");
            match item {
                Some((tex_name, png)) => {
                    println!(
                        "  mat[{mi}] {mat_name}: {tex_name} ({} bytes PNG)",
                        png.len()
                    );
                }
                None => println!("  mat[{mi}] {mat_name}: sin textura embebida"),
            }
        }
        println!("GLB escrito en {} ({file_len} bytes)", out.display());
        return Ok(());
    }

    let skel = skeleton.ok_or_else(|| {
        anyhow::anyhow!(
            "no se localizaron mallas con skinning ni esqueleto en {}",
            pkz.display()
        )
    })?;
    glb::write_glb_skeleton(&skel, out)
        .with_context(|| format!("escribiendo {}", out.display()))?;
    println!("GLB escrito (solo esqueleto) en {}", out.display());
    Ok(())
}

fn pick_mesh<'a>(
    meshes: &'a [SkinnedMesh],
    name: Option<&str>,
    offset: Option<usize>,
) -> Option<&'a SkinnedMesh> {
    if let Some(off) = offset {
        if let Some(found) = meshes.iter().find(|m| m.source_offset == off) {
            return Some(found);
        }
    }
    if let Some(wanted) = name {
        let wanted_low = wanted.to_ascii_lowercase();
        if let Some(found) = meshes
            .iter()
            .find(|m| m.name.to_ascii_lowercase() == wanted_low)
        {
            return Some(found);
        }
        if let Some(found) = meshes
            .iter()
            .find(|m| m.name.to_ascii_lowercase().contains(&wanted_low))
        {
            return Some(found);
        }
    }
    meshes
        .iter()
        .find(|m| m.name.to_ascii_lowercase().starts_with("spidermanclassic"))
        .or_else(|| meshes.iter().max_by_key(|m| m.vertices.len()))
}
