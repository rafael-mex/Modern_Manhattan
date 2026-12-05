use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use tasm_asset::catalog;
use tasm_asset::dds;
use tasm_asset::pkz::PkzArchive;

/// Extrae una entrada de un PKZ y muestra sus metadatos.
pub fn extract_one(pkz: &Path, index: usize, out: &Path) -> Result<()> {
    let archive = PkzArchive::open(pkz)?;
    let data = archive.read_entry(index)?;
    let metadata = catalog::scan_entry(&data);
    fs::create_dir_all(out)?;

    let stem = pkz
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("entry");
    let path = out.join(format!("{stem}_{index:05}.bin"));
    fs::write(&path, &data).with_context(|| format!("escribiendo {}", path.display()))?;

    println!("archivo        : {}", pkz.display());
    println!("entrada        : {index} de {}", archive.entry_count());
    println!("offset logico  : {}", archive.entry_offset(index));
    println!("tamano         : {} bytes", data.len());
    println!("magic          : {}", metadata.magic_hex);
    println!("tipo           : {}", metadata.kind.as_str());
    if let Some(detail) = &metadata.detail {
        println!("detalle        : {detail}");
    }
    if let Some(name) = &metadata.detected_name {
        println!("nombre probable: {name}");
    }
    println!("salida         : {}", path.display());
    Ok(())
}

/// Exporta el DDS embebido en un `.bin` extraido a PNG.
pub fn dds_to_png(bin: &Path, out: &Path) -> Result<()> {
    let data = fs::read(bin).with_context(|| format!("leyendo {}", bin.display()))?;
    let stem = bin
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("texture");
    let path = out.join(format!("{stem}.png"));
    let info = dds::export_png(&data, &path)?;

    println!("entrada        : {}", bin.display());
    println!("dds offset     : {}", info.offset);
    println!("dimensiones    : {}x{}", info.width, info.height);
    println!("mips           : {}", info.mipmaps);
    println!(
        "formato        : {} ({:?})",
        info.format.name(),
        info.fourcc
    );
    if let Some(expected) = info.expected_data_size() {
        println!("datos esperados: {expected} bytes");
        println!("datos present. : {} bytes", info.available_data(data.len()));
    }
    println!("png            : {}", path.display());
    Ok(())
}
