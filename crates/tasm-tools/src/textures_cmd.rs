use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use tasm_asset::dds;
use tasm_asset::pkz::PkzArchive;

/// Extrae todas las texturas DDS completas de un PKZ.
///
/// A diferencia de `extract`, que devuelve una entrada (trozo del flujo
/// logico), este comando reconstruye cada recurso DDS completo aunque cruce
/// varias entradas del contenedor.
pub fn run(pkz: &Path, out: &Path, png: bool, limit: usize) -> Result<()> {
    let archive = PkzArchive::open(pkz)?;
    let header = archive.header();
    let stream = archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", pkz.display()))?;

    let mut textures = dds::scan_textures(&stream);
    if limit > 0 {
        textures.truncate(limit);
    }

    fs::create_dir_all(out)?;
    let mut written = 0usize;
    let mut pngs = 0usize;

    for (index, texture) in textures.iter().enumerate() {
        let stem = texture.file_stem(index);
        let dds_path = out.join(format!("{stem}.dds"));
        fs::write(&dds_path, texture.bytes(&stream))
            .with_context(|| format!("escribiendo {}", dds_path.display()))?;
        written += 1;
        if png {
            let png_path = out.join(format!("{stem}.png"));
            match dds::export_png_at(&stream, &texture.info, &png_path) {
                Ok(()) => pngs += 1,
                Err(error) => eprintln!("  AVISO {stem}: {error}"),
            }
        }
    }

    println!("archivo        : {}", pkz.display());
    println!("flujo logico   : {} bytes", stream.len());
    println!("texturas DDS   : {}", textures.len());
    println!("dds escritos   : {written}");
    if png {
        println!("png escritos   : {pngs}");
    }
    println!("salida         : {}", out.display());
    Ok(())
}

/// Muestra un resumen de las texturas sin escribir nada.
pub fn list(pkz: &Path, limit: usize) -> Result<()> {
    let archive = PkzArchive::open(pkz)?;
    let header = archive.header();
    let stream = archive
        .read_stream_until(header.total_uncompressed as usize)
        .with_context(|| format!("descomprimiendo {}", pkz.display()))?;
    let textures = dds::scan_textures(&stream);

    println!("archivo        : {}", pkz.display());
    println!("texturas DDS   : {}", textures.len());
    println!(
        "{:>5} {:>10} {:>5} {:>5} {:>4} {:>5} {:>12}  nombre",
        "#", "offset", "ancho", "alto", "mip", "fmt", "bytes"
    );
    let mut total = 0u64;
    for (index, texture) in textures.iter().enumerate() {
        total += texture.total_size as u64;
        if limit > 0 && index >= limit {
            continue;
        }
        println!(
            "{:>5} {:>10} {:>5} {:>5} {:>4} {:>5} {:>12}  {}",
            index,
            texture.offset,
            texture.info.width,
            texture.info.height,
            texture.info.mipmaps,
            texture.info.format.name(),
            texture.total_size,
            texture.name.as_deref().unwrap_or("(sin nombre)")
        );
    }
    println!("total DDS      : {total} bytes");
    Ok(())
}
