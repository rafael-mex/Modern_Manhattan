use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod catalog_cmd;
mod extract_cmd;
mod material_cmd;
mod mesh_cmd;
mod skinned_cmd;
mod textures_cmd;
mod verify_cmd;
mod walk;

/// Herramientas de solo lectura para los assets de The Amazing Spider-Man (2012).
#[derive(Debug, Parser)]
#[command(name = "tasm-tools", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Valida en paralelo los PKZ estandar de una carpeta Data.
    #[command(name = "verify-all")]
    VerifyAll {
        /// Carpeta que contiene los .pkz (se recorre recursivamente).
        data: PathBuf,
        /// Numero de hilos de Rayon.
        #[arg(long, default_value_t = 8)]
        jobs: usize,
    },
    /// Genera una base de datos SQLite con el catalogo global de assets.
    Catalog {
        /// Carpeta que contiene los .pkz (se recorre recursivamente).
        data: PathBuf,
        /// Ruta del archivo SQLite de salida.
        #[arg(long, default_value = "asset_catalog.db")]
        out: PathBuf,
        /// Sobrescribe la base de datos si ya existe.
        #[arg(long)]
        force: bool,
    },
    /// Extrae una entrada concreta de un PKZ.
    Extract {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Indice de entrada (0-based).
        index: usize,
        /// Directorio de salida.
        #[arg(long, default_value = "extracted")]
        out: PathBuf,
    },
    /// Busca un DDS embebido y lo exporta a PNG.
    #[command(name = "dds-to-png")]
    DdsToPng {
        /// Archivo .bin extraido del PKZ.
        bin: PathBuf,
        /// Directorio de salida.
        #[arg(long, default_value = "png")]
        out: PathBuf,
    },
    /// Extrae todas las texturas DDS completas de un PKZ (reconstruye recursos
    /// que cruzan varias entradas del contenedor).
    Textures {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Directorio de salida.
        #[arg(long, default_value = "textures")]
        out: PathBuf,
        /// Exporta tambien un PNG por textura.
        #[arg(long)]
        png: bool,
        /// Limita el numero de texturas procesadas (0 = todas).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// Lista las texturas DDS de un PKZ sin escribir archivos.
    #[command(name = "list-textures")]
    ListTextures {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Limita el numero de filas mostradas (0 = todas).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// Exporta a OBJ las mallas estaticas de un PKZ.
    #[command(name = "mesh-to-obj")]
    MeshToObj {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Directorio de salida.
        #[arg(long, default_value = "meshes")]
        out: PathBuf,
        /// Solo recursos cuyo nombre contenga este texto.
        #[arg(long)]
        name: Option<String>,
        /// Offset logico exacto del recurso 0x26 a exportar.
        #[arg(long)]
        offset: Option<usize>,
        /// Limita el numero de mallas exportadas (0 = todas).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// Lista las mallas estaticas detectadas en un PKZ.
    #[command(name = "list-meshes")]
    ListMeshes {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Solo recursos cuyo nombre contenga este texto.
        #[arg(long)]
        name: Option<String>,
        /// Limita el numero de filas mostradas (0 = todas).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// Lista materiales y resuelve sus texturas DDS dentro de un PKZ.
    #[command(name = "list-materials")]
    ListMaterials {
        /// Archivo .pkz.
        pkz: PathBuf,
        /// Solo recursos cuyo nombre contenga este texto.
        #[arg(long)]
        name: Option<String>,
        /// Offset logico exacto del recurso 0x26 a inspeccionar.
        #[arg(long)]
        offset: Option<usize>,
        /// Limita el numero de recursos procesados (0 = todos).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
    /// Exporta a glTF binario (.glb) el esqueleto con skinning (Char_Spiderman).
    #[command(name = "export-skinned")]
    ExportSkinned {
        /// Archivo .pkz (personaje/traje).
        pkz: PathBuf,
        /// Solo recursos cuyo nombre contenga este texto.
        #[arg(long)]
        name: Option<String>,
        /// Offset logico exacto del recurso 0x26 a inspeccionar.
        #[arg(long)]
        offset: Option<usize>,
        /// Ruta de salida .glb.
        #[arg(long, default_value = "spiderman.glb")]
        out: PathBuf,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::VerifyAll { data, jobs } => verify_cmd::run(&data, jobs),
        Command::Catalog { data, out, force } => {
            catalog_cmd::run(&data, &out, force).map(|()| true)
        }
        Command::Extract { pkz, index, out } => {
            extract_cmd::extract_one(&pkz, index, &out).map(|()| true)
        }
        Command::DdsToPng { bin, out } => extract_cmd::dds_to_png(&bin, &out).map(|()| true),
        Command::Textures {
            pkz,
            out,
            png,
            limit,
        } => textures_cmd::run(&pkz, &out, png, limit).map(|()| true),
        Command::ListTextures { pkz, limit } => textures_cmd::list(&pkz, limit).map(|()| true),
        Command::MeshToObj {
            pkz,
            out,
            name,
            offset,
            limit,
        } => mesh_cmd::run(&pkz, &out, name.as_deref(), offset, limit).map(|()| true),
        Command::ListMeshes { pkz, name, limit } => {
            mesh_cmd::list(&pkz, name.as_deref(), limit).map(|()| true)
        }
        Command::ListMaterials {
            pkz,
            name,
            offset,
            limit,
        } => material_cmd::list(&pkz, name.as_deref(), offset, limit).map(|()| true),
        Command::ExportSkinned {
            pkz,
            name,
            offset,
            out,
        } => skinned_cmd::run(&pkz, name.as_deref(), offset, &out).map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
