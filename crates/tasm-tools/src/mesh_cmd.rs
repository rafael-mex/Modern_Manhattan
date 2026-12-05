use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};

use tasm_asset::mesh::{self, RESOURCE_SIG};
use tasm_asset::pkz::PkzArchive;

fn load_stream(pkz: &Path) -> Result<Vec<u8>> {
    let archive = PkzArchive::open(pkz)?;
    let header = archive.header();
    archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", pkz.display()))
}

fn select_locations(
    stream: &[u8],
    name: Option<&str>,
    offset: Option<usize>,
) -> Result<Vec<mesh::MeshLocation>> {
    let mut locations = if let Some(offset) = offset {
        if stream.get(offset..offset + 8) != Some(RESOURCE_SIG.as_slice()) {
            bail!("el offset {offset} no apunta a un registro de recurso 0x26 valido");
        }
        mesh::scan_mesh_resource_at(stream, offset)
    } else {
        mesh::scan_mesh_locations(stream, name)
    };

    if let (Some(filter), Some(_)) = (name, offset) {
        let filter = filter.to_ascii_lowercase();
        locations.retain(|location| {
            location
                .resource_name
                .to_ascii_lowercase()
                .contains(&filter)
        });
    }
    Ok(locations)
}

/// Exporta a OBJ las mallas estaticas localizadas en un PKZ.
pub fn run(
    pkz: &Path,
    out: &Path,
    name: Option<&str>,
    offset: Option<usize>,
    limit: usize,
) -> Result<()> {
    let stream = load_stream(pkz)?;
    let mut locations = select_locations(&stream, name, offset)?;
    if locations.is_empty() {
        println!("No se han encontrado mallas con los filtros indicados.");
        return Ok(());
    }
    if limit > 0 {
        locations.truncate(limit);
    }

    fs::create_dir_all(out).with_context(|| format!("creando {}", out.display()))?;

    let total = locations.len();
    let mut written = 0usize;
    let mut failed = 0usize;
    let mut vertices = 0usize;
    let mut triangles = 0usize;

    for (index, location) in locations.iter().enumerate() {
        let Some(mesh) = mesh::parse_mesh(&stream, location) else {
            eprintln!(
                "aviso: no se pudo decodificar {} en el offset {}",
                location.resource_name, location.resource_offset
            );
            failed += 1;
            continue;
        };
        let mut stem = mesh::safe_file_stem(&location.resource_name);
        if stem.len() > 80 {
            stem.truncate(80);
        }
        let filename = format!("{stem}_{:08x}_{index:03}.obj", location.resource_offset);
        let path = out.join(filename);
        mesh::export_obj(&mesh, &path)?;

        println!(
            "[{}/{}] {} -> {} ({} vtx, {} tri, stride {})",
            index + 1,
            total,
            location.resource_name,
            path.display(),
            mesh.vertex_count(),
            mesh.triangle_count(),
            mesh.stride
        );
        written += 1;
        vertices += mesh.vertex_count();
        triangles += mesh.triangle_count();
    }

    println!(
        "Mallas exportadas: {written} ({vertices} vertices, {triangles} triangulos), fallidas: {failed}"
    );
    Ok(())
}

/// Lista las mallas detectadas sin escribir geometria.
pub fn list(pkz: &Path, name: Option<&str>, limit: usize) -> Result<()> {
    let stream = load_stream(pkz)?;
    let mut locations = mesh::scan_mesh_locations(&stream, name);
    if locations.is_empty() {
        println!("No se han encontrado mallas con los filtros indicados.");
        return Ok(());
    }
    if limit > 0 {
        locations.truncate(limit);
    }

    println!(
        "{:<44} {:>12} {:>6} {:>8} {:>8} {:>8}  dimensiones",
        "recurso", "offset", "stride", "vtx", "idx", "tri"
    );
    for location in &locations {
        let size = location.bounds.size();
        println!(
            "{:<44} {:>12} {:>6} {:>8} {:>8} {:>8}  {:.2} x {:.2} x {:.2}",
            truncate(&location.resource_name, 44),
            location.resource_offset,
            location.stride,
            location.vertex_count,
            location.index_count,
            location.triangle_count(),
            size[0],
            size[1],
            size[2]
        );
    }
    println!(
        "Total: {} mallas (triangulos maximos: {})",
        locations.len(),
        locations
            .iter()
            .map(mesh::MeshLocation::triangle_count)
            .sum::<usize>()
    );
    Ok(())
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(3)).collect();
    out.push_str("...");
    out
}
