use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use indicatif::{ProgressBar, ProgressStyle};
use rayon::prelude::*;
use tasm_asset::error::AssetError;
use tasm_asset::pkz::{PkzArchive, VerifyReport};

use crate::walk;

enum Outcome {
    Ok(VerifyReport),
    Skipped(u32),
    Failed(String),
}

/// Valida en paralelo todos los PKZ de `data`. Devuelve `true` si todos los
/// contenedores estandar son validos.
pub fn run(data: &Path, jobs: usize) -> Result<bool> {
    let files = walk::find_pkz(data)?;
    anyhow::ensure!(
        !files.is_empty(),
        "no se encontro ningun .pkz en {}",
        data.display()
    );

    let bar = progress(files.len());
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(jobs.max(1))
        .build()
        .context("creando pool de Rayon")?;
    let outcomes = pool.install(|| {
        files
            .par_iter()
            .map(|path| {
                bar.inc(1);
                bar.set_message(
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("?")
                        .to_owned(),
                );
                match PkzArchive::open(path) {
                    Ok(archive) => Outcome::Ok(archive.verify()),
                    Err(AssetError::NotStandard { magic, .. }) => Outcome::Skipped(magic),
                    Err(error) => Outcome::Failed(error.to_string()),
                }
            })
            .collect::<Vec<_>>()
    });
    bar.finish_and_clear();

    let mut standard = 0usize;
    let mut skipped: BTreeMap<u32, usize> = BTreeMap::new();
    let mut failed: Vec<(PathBuf, String)> = Vec::new();
    let mut page_failures: Vec<(PathBuf, usize, String)> = Vec::new();
    let mut invalid: Vec<(PathBuf, i64)> = Vec::new();
    let mut large_padding: Vec<(PathBuf, u64)> = Vec::new();
    let mut pages = 0usize;
    let mut expected = 0u64;
    let mut produced = 0u64;

    for (path, outcome) in files.iter().zip(outcomes) {
        match outcome {
            Outcome::Ok(report) => {
                standard += 1;
                pages += report.pages;
                expected += report.expected;
                produced += report.produced;
                if !report.failures.is_empty() {
                    for (page, error) in &report.failures {
                        page_failures.push((path.clone(), *page, error.clone()));
                    }
                } else if !report.is_valid() {
                    invalid.push((path.clone(), report.delta()));
                }
                if report.padding() > u64::from(report.page_size) {
                    large_padding.push((path.clone(), report.padding()));
                }
            }
            Outcome::Skipped(magic) => *skipped.entry(magic).or_default() += 1,
            Outcome::Failed(error) => failed.push((path.clone(), error)),
        }
    }

    println!("PKZ encontrados          : {}", files.len());
    println!("Estandar 0xBABEB1B0      : {standard}");
    println!(
        "Omitidos (otro magic)    : {}",
        skipped.values().sum::<usize>()
    );
    for (magic, count) in &skipped {
        println!("  0x{magic:08X}             : {count}");
    }
    println!("Errores de apertura      : {}", failed.len());
    println!("Paginas descomprimidas   : {pages}");
    println!("Logico esperado          : {expected} bytes");
    println!("Logico producido         : {produced} bytes");
    println!(
        "Delta (relleno)          : {:+} bytes",
        produced as i64 - expected as i64
    );
    println!("Fallos de pagina         : {}", page_failures.len());
    println!("Flujos truncados         : {}", invalid.len());
    println!(
        "Relleno > page_size      : {} archivos (informativo)",
        large_padding.len()
    );

    for (path, error) in failed.iter().take(20) {
        println!("  ERROR {}: {error}", path.display());
    }
    for (path, page, error) in page_failures.iter().take(20) {
        println!("  PAGINA {} pagina {page}: {error}", path.display());
    }
    for (path, delta) in invalid.iter().take(20) {
        println!("  TRUNCADO {}: delta {delta:+}", path.display());
    }
    for (path, padding) in large_padding.iter().take(20) {
        println!("  RELLENO {}: +{padding} bytes", path.display());
    }

    let ok = failed.is_empty() && page_failures.is_empty() && invalid.is_empty();
    if ok {
        println!(
            "\nRESULTADO: OK. {standard} PKZ estandar validos, {pages} paginas, {} logicos.",
            format_bytes(expected)
        );
    } else {
        println!("\nRESULTADO: FALLOS detectados.");
    }
    Ok(ok)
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
