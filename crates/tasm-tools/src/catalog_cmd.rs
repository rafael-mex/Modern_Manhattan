use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use rusqlite::{params, Connection};
use tasm_asset::catalog;
use tasm_asset::error::AssetError;
use tasm_asset::pkz::PkzArchive;

use crate::walk;

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -64000;

CREATE TABLE pkz (
    id                  INTEGER PRIMARY KEY,
    archivo_pkz         TEXT NOT NULL UNIQUE,
    entradas            INTEGER NOT NULL,
    paginas             INTEGER NOT NULL,
    total_comprimido    INTEGER NOT NULL,
    total_descomprimido INTEGER NOT NULL,
    page_size           INTEGER NOT NULL,
    data_offset         INTEGER NOT NULL,
    max_uncompressed    INTEGER NOT NULL
);

CREATE TABLE entries (
    id               INTEGER PRIMARY KEY,
    pkz_id           INTEGER NOT NULL REFERENCES pkz(id),
    archivo_pkz      TEXT NOT NULL,
    indice_entrada   INTEGER NOT NULL,
    offset_logico    INTEGER NOT NULL,
    tamano_bytes     INTEGER NOT NULL,
    nombre_detectado TEXT,
    magic_hex        TEXT NOT NULL,
    tipo_clasificado TEXT NOT NULL,
    detalle          TEXT
);

CREATE INDEX idx_entries_pkz   ON entries(pkz_id);
CREATE INDEX idx_entries_kind  ON entries(tipo_clasificado);
CREATE INDEX idx_entries_magic ON entries(magic_hex);
CREATE INDEX idx_entries_size  ON entries(tamano_bytes);

CREATE TABLE db_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

struct PendingEntry {
    index: usize,
    offset: usize,
    size: usize,
    name: Option<String>,
    magic: String,
    kind: &'static str,
    detail: Option<String>,
}

/// Genera el catalogo SQLite de todos los PKZ de `data`.
pub fn run(data: &Path, out: &Path, force: bool) -> Result<()> {
    let files = walk::find_pkz(data)?;
    anyhow::ensure!(
        !files.is_empty(),
        "no se encontro ningun .pkz en {}",
        data.display()
    );

    if out.exists() {
        if !force {
            bail!(
                "{} ya existe; usa --force para sobrescribirlo",
                out.display()
            );
        }
        remove_db(out)?;
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut conn = Connection::open(out)
        .with_context(|| format!("abriendo la base de datos {}", out.display()))?;
    conn.execute_batch(SCHEMA)
        .context("creando el esquema SQLite")?;

    let bar = progress(files.len());
    let mut standard = 0usize;
    let mut skipped: BTreeMap<u32, usize> = BTreeMap::new();
    let mut entries_total = 0u64;
    let mut expected_total = 0u64;
    let mut pages_total = 0u64;

    {
        let tx = conn.transaction().context("iniciando transaccion")?;
        {
            let mut insert_pkz = tx.prepare(
                "INSERT INTO pkz (archivo_pkz, entradas, paginas, total_comprimido, total_descomprimido, page_size, data_offset, max_uncompressed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut insert_entry = tx.prepare(
                "INSERT INTO entries (pkz_id, archivo_pkz, indice_entrada, offset_logico, tamano_bytes, nombre_detectado, magic_hex, tipo_clasificado, detalle)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;

            for path in &files {
                bar.inc(1);
                bar.set_message(
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("?")
                        .to_owned(),
                );
                let archive = match PkzArchive::open(path) {
                    Ok(archive) => archive,
                    Err(AssetError::NotStandard { magic, .. }) => {
                        *skipped.entry(magic).or_default() += 1;
                        continue;
                    }
                    Err(error) => {
                        bar.suspend(|| eprintln!("  ERROR {}: {error}", path.display()));
                        continue;
                    }
                };

                let relative = path
                    .strip_prefix(data)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let header = archive.header();
                insert_pkz.execute(params![
                    relative,
                    header.file_count,
                    archive.page_count() as u32,
                    header.total_compressed,
                    header.total_uncompressed,
                    header.page_size,
                    header.data_offset,
                    header.max_uncompressed,
                ])?;
                let pkz_id = tx.last_insert_rowid();
                standard += 1;
                expected_total += u64::from(header.total_uncompressed);
                pages_total += archive.page_count() as u64;

                let mut pending = Vec::with_capacity(archive.entry_count());
                archive
                    .for_each_entry(|index, bytes| -> tasm_asset::Result<()> {
                        let metadata = catalog::scan_entry(bytes);
                        pending.push(PendingEntry {
                            index,
                            offset: archive.entry_offset(index),
                            size: bytes.len(),
                            name: metadata.detected_name,
                            magic: metadata.magic_hex,
                            kind: metadata.kind.as_str(),
                            detail: metadata.detail,
                        });
                        Ok(())
                    })
                    .with_context(|| format!("recorriendo {}", path.display()))?;

                for entry in pending {
                    insert_entry.execute(params![
                        pkz_id,
                        relative,
                        entry.index as i64,
                        entry.offset as i64,
                        entry.size as i64,
                        entry.name,
                        entry.magic,
                        entry.kind,
                        entry.detail,
                    ])?;
                    entries_total += 1;
                }
            }

            let generated = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            tx.execute(
                "INSERT INTO db_meta (key, value) VALUES ('version', '1'), ('generated_unix', ?1), ('source_data', ?2), ('entries', ?3)",
                params![generated.to_string(), data.display().to_string(), entries_total.to_string()],
            )?;
        }
        tx.commit().context("confirmando la transaccion")?;
    }
    bar.finish_and_clear();

    let db_entries: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))?;
    let db_bytes: i64 = conn.query_row(
        "SELECT COALESCE(SUM(tamano_bytes), 0) FROM entries",
        [],
        |row| row.get(0),
    )?;

    println!("Base de datos            : {}", out.display());
    println!("PKZ encontrados          : {}", files.len());
    println!("PKZ estandar indexados   : {standard}");
    println!(
        "PKZ omitidos (otro magic): {}",
        skipped.values().sum::<usize>()
    );
    for (magic, count) in &skipped {
        println!("  0x{magic:08X}             : {count}");
    }
    println!("Entradas indexadas       : {db_entries}");
    println!("Bytes logicos indexados  : {db_bytes}");
    println!("Paginas totales          : {pages_total}");
    println!("Logico esperado (PKZ)    : {expected_total}");

    anyhow::ensure!(
        db_entries == entries_total as i64,
        "conteo inconsistente: BD={db_entries}, esperado={entries_total}"
    );
    anyhow::ensure!(
        db_bytes as u64 == expected_total,
        "bytes inconsistentes: BD={db_bytes}, esperado={expected_total}"
    );

    println!("\nDistribucion por tipo:");
    let mut stmt = conn.prepare(
        "SELECT tipo_clasificado, COUNT(*), SUM(tamano_bytes)
         FROM entries GROUP BY tipo_clasificado ORDER BY 2 DESC",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let bytes: i64 = row.get(2)?;
        println!(
            "  {kind:16} {count:8}  {:>12} bytes",
            format_bytes(bytes as u64)
        );
    }

    println!("\nFirmas mas frecuentes entre recursos desconocidos:");
    let mut stmt = conn.prepare(
        "SELECT magic_hex, COUNT(*), SUM(tamano_bytes)
         FROM entries
         WHERE tipo_clasificado = 'binary_unknown'
         GROUP BY magic_hex ORDER BY 3 DESC LIMIT 15",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let magic: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let bytes: i64 = row.get(2)?;
        println!(
            "  {magic:16} {count:6}  {:>12} bytes",
            format_bytes(bytes as u64)
        );
    }

    println!("\nRESULTADO: catalogo generado correctamente.");
    Ok(())
}

fn remove_db(path: &Path) -> Result<()> {
    std::fs::remove_file(path)?;
    for suffix in ["-wal", "-shm"] {
        let sidecar = path.with_file_name(format!(
            "{}{suffix}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        if sidecar.exists() {
            std::fs::remove_file(sidecar)?;
        }
    }
    Ok(())
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

fn progress(len: usize) -> ProgressBar {
    let bar = ProgressBar::new(len as u64);
    let style =
        ProgressStyle::with_template("[{elapsed_precise}] {bar:40.cyan/blue} {pos}/{len} {msg}")
            .unwrap_or_else(|_| ProgressStyle::default_bar());
    bar.set_style(style.progress_chars("##-"));
    bar.enable_steady_tick(Duration::from_millis(200));
    bar
}
