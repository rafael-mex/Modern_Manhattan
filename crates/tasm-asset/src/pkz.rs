//! Contenedor PKZ de Beenox/Goliath.
//!
//! Formato validado sobre la instalacion local:
//!
//! ```text
//! 0x00  u32  magic                0xBABEB1B0
//! 0x04  u32  page_size            0x8000
//! 0x08  u32  data_offset          0x8000 | 0x10000 | 0x20000
//! 0x0C  u32  max_uncompressed     maximo de una entrada
//! 0x10  u32  file_count
//! 0x14  u32  total_compressed
//! 0x18  u32  total_uncompressed
//! 0x1C  u32[file_count]  offsets acumulados de tamano descomprimido
//! ..    u32[file_count]  tabla secundaria (IDs no decrecientes)
//! ..    relleno hasta data_offset
//! data_offset: page_count paginas de page_size bytes
//! ```
//!
//! Cada pagina es `[78 01][deflate crudo]` rellenada hasta `page_size`. La
//! concatenacion de las paginas descomprimidas es el flujo logico y cada
//! entrada es una rebanada segun la tabla acumulada.

use std::fs::File;
use std::path::{Path, PathBuf};

use flate2::{Decompress, FlushDecompress};
use memmap2::Mmap;

use crate::error::{AssetError, Result};

/// Magic de los contenedores PKZ estandar.
pub const PKZ_MAGIC: u32 = 0xBABE_B1B0;
/// Tamano de la cabecera fija.
pub const HEADER_SIZE: usize = 28;

/// Cabecera de un PKZ estandar.
#[derive(Debug, Clone, Copy)]
pub struct PkzHeader {
    pub magic: u32,
    pub page_size: u32,
    pub data_offset: u32,
    pub max_uncompressed: u32,
    pub file_count: u32,
    pub total_compressed: u32,
    pub total_uncompressed: u32,
}

impl PkzHeader {
    fn parse(raw: &[u8]) -> Self {
        let u = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        Self {
            magic: u(0),
            page_size: u(4),
            data_offset: u(8),
            max_uncompressed: u(12),
            file_count: u(16),
            total_compressed: u(20),
            total_uncompressed: u(24),
        }
    }
}

/// Resultado de validar todas las paginas de un archivo.
#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub path: PathBuf,
    pub page_size: u32,
    pub pages: usize,
    pub expected: u64,
    pub produced: u64,
    pub failures: Vec<(usize, String)>,
}

impl VerifyReport {
    /// Diferencia entre lo producido y lo esperado.
    ///
    /// Cada pagina comprimida (0x8000 bytes) descomprime a un bloque de tamano
    /// variable (hasta `max_uncompressed`), por lo que el relleno final puede
    /// superar un `page_size`. Un delta positivo es relleno valido; uno
    /// negativo indicaria un flujo truncado.
    pub fn delta(&self) -> i64 {
        self.produced as i64 - self.expected as i64
    }

    /// Relleno final en bytes (nunca negativo).
    pub fn padding(&self) -> u64 {
        self.produced.saturating_sub(self.expected)
    }

    /// Considera valido el archivo si no hubo fallos de pagina y el flujo
    /// producido cubre todo el tamano logico declarado.
    pub fn is_valid(&self) -> bool {
        self.failures.is_empty() && self.produced >= self.expected
    }
}

/// Archivo PKZ abierto en modo de solo lectura mediante `mmap`.
pub struct PkzArchive {
    path: PathBuf,
    mmap: Mmap,
    header: PkzHeader,
    cumulative: Vec<u32>,
    groups: Vec<u32>,
    page_count: usize,
}

impl PkzArchive {
    /// Abre y valida la cabecera y las tablas de un PKZ.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path)?;
        let mmap = unsafe { Mmap::map(&file)? };

        if mmap.len() < HEADER_SIZE {
            return Err(AssetError::TruncatedHeader { path });
        }
        let header = PkzHeader::parse(&mmap[..HEADER_SIZE]);
        if header.magic != PKZ_MAGIC {
            return Err(AssetError::NotStandard {
                path,
                magic: header.magic,
            });
        }
        if header.page_size == 0 {
            return Err(AssetError::InvalidHeader {
                path,
                reason: "page_size == 0".into(),
            });
        }
        let count = header.file_count as usize;
        if count == 0 {
            return Err(AssetError::InvalidHeader {
                path,
                reason: "file_count == 0".into(),
            });
        }
        let tables_end = HEADER_SIZE
            .checked_add(count.saturating_mul(8))
            .ok_or_else(|| AssetError::InvalidHeader {
                path: path.clone(),
                reason: "tablas desbordan usize".into(),
            })?;
        let data_offset = header.data_offset as usize;
        if tables_end > mmap.len() || data_offset > mmap.len() || tables_end > data_offset {
            return Err(AssetError::InvalidHeader {
                path,
                reason: format!(
                    "tablas/data_offset fuera de rango (tables_end={tables_end}, data_offset={data_offset}, len={})",
                    mmap.len()
                ),
            });
        }
        let payload = mmap.len() - data_offset;
        let page_size = header.page_size as usize;
        if !payload.is_multiple_of(page_size) {
            return Err(AssetError::InvalidHeader {
                path,
                reason: format!(
                    "payload de {payload} bytes no es multiplo de page_size {page_size}"
                ),
            });
        }

        let mut cursor = HEADER_SIZE;
        let mut cumulative = Vec::with_capacity(count);
        for _ in 0..count {
            cumulative.push(read_u32(&mmap, &mut cursor));
        }
        let mut groups = Vec::with_capacity(count);
        for _ in 0..count {
            groups.push(read_u32(&mmap, &mut cursor));
        }
        if cumulative.windows(2).any(|w| w[1] < w[0]) {
            return Err(AssetError::InvalidHeader {
                path,
                reason: "tabla acumulada no monotona".into(),
            });
        }
        if cumulative[count - 1] != header.total_uncompressed {
            return Err(AssetError::InvalidHeader {
                path,
                reason: format!(
                    "ultimo offset {} != total_uncompressed {}",
                    cumulative[count - 1],
                    header.total_uncompressed
                ),
            });
        }

        Ok(Self {
            path,
            mmap,
            header,
            cumulative,
            groups,
            page_count: payload / page_size,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn header(&self) -> PkzHeader {
        self.header
    }

    pub fn page_count(&self) -> usize {
        self.page_count
    }

    pub fn entry_count(&self) -> usize {
        self.header.file_count as usize
    }

    pub fn groups(&self) -> &[u32] {
        &self.groups
    }

    /// Offset logico (en el flujo descomprimido) de la entrada `index`.
    pub fn entry_offset(&self, index: usize) -> usize {
        if index == 0 {
            0
        } else {
            self.cumulative[index - 1] as usize
        }
    }

    /// Tamano descomprimido de la entrada `index`.
    pub fn entry_size(&self, index: usize) -> usize {
        self.cumulative[index] as usize - self.entry_offset(index)
    }

    fn page(&self, index: usize) -> &[u8] {
        let page_size = self.header.page_size as usize;
        let start = self.header.data_offset as usize + index * page_size;
        &self.mmap[start..start + page_size]
    }

    /// Descomprime una pagina concreta.
    ///
    /// Se prueba primero deflate crudo saltando la cabecera zlib `78 01`
    /// (caso observado en todos los archivos), luego zlib estandar y por
    /// ultimo deflate crudo desde el inicio. La ultima pagina puede contener
    /// relleno, por lo que se conserva la salida parcial si el stream no
    /// termina correctamente.
    pub fn decompress_page(&self, index: usize) -> Result<Vec<u8>> {
        let page = self.page(index);
        let expected = (self.page_count == self.entry_count()).then(|| self.entry_size(index));
        if expected == Some(0) {
            return Ok(Vec::new());
        }
        let capacity = expected.unwrap_or_else(|| {
            (self.header.page_size as usize)
                .saturating_mul(64)
                .max(self.header.max_uncompressed as usize)
        });
        let mut last_error = String::from("pagina vacia");

        let mut attempts: [(usize, bool); 3] = [(0, true), (0, false), (0, false)];
        let mut attempts_len = 0;
        if is_zlib_header(page) {
            attempts[attempts_len] = (2, false);
            attempts_len += 1;
        }
        attempts[attempts_len] = (0, true);
        attempts_len += 1;
        attempts[attempts_len] = (0, false);
        attempts_len += 1;

        for &(skip, zlib) in &attempts[..attempts_len] {
            if skip >= page.len() {
                continue;
            }
            let mut output = vec![0u8; capacity];
            let mut decoder = Decompress::new(zlib);
            let input = &page[skip..];
            let mut attempt_err = None;
            loop {
                let before_in = decoder.total_in() as usize;
                let before_out = decoder.total_out() as usize;
                let flush = if expected.is_some() {
                    FlushDecompress::Sync
                } else {
                    FlushDecompress::Finish
                };
                match decoder.decompress(&input[before_in..], &mut output[before_out..], flush) {
                    Ok(status) => {
                        let after_in = decoder.total_in() as usize;
                        let after_out = decoder.total_out() as usize;
                        if after_out >= capacity
                            || matches!(status, flate2::Status::StreamEnd)
                            || (after_in == before_in && after_out == before_out)
                        {
                            break;
                        }
                    }
                    Err(error) => {
                        attempt_err = Some(error.to_string());
                        break;
                    }
                }
            }
            let produced = decoder.total_out() as usize;
            if produced > 0 {
                if let Some(exp) = expected {
                    output.resize(exp, 0);
                } else {
                    output.truncate(produced.min(capacity));
                }
                return Ok(output);
            }
            if let Some(err) = attempt_err {
                last_error = err;
            }
        }
        Err(AssetError::Inflate {
            path: self.path.clone(),
            page: index,
            reason: last_error,
        })
    }

    /// Concatena las paginas hasta cubrir `needed` bytes del flujo logico.
    pub fn read_stream_until(&self, needed: usize) -> Result<Vec<u8>> {
        let target = needed.min(self.header.total_uncompressed as usize);
        let mut stream = Vec::with_capacity(target.min(64 * 1024 * 1024));
        for page_index in 0..self.page_count {
            if stream.len() >= target {
                break;
            }
            stream.extend_from_slice(&self.decompress_page(page_index)?);
        }
        if stream.len() < target {
            return Err(AssetError::TruncatedStream {
                path: self.path.clone(),
                expected: target,
                actual: stream.len(),
            });
        }
        stream.truncate(target);
        Ok(stream)
    }

    /// Lee una entrada completa.
    pub fn read_entry(&self, index: usize) -> Result<Vec<u8>> {
        if index >= self.entry_count() {
            return Err(AssetError::EntryOutOfRange {
                path: self.path.clone(),
                index,
                count: self.entry_count(),
            });
        }
        if self.page_count == self.entry_count() {
            return self.decompress_page(index);
        }
        let start = self.entry_offset(index);
        let end = self.cumulative[index] as usize;
        let stream = self.read_stream_until(end)?;
        Ok(stream[start..end].to_vec())
    }

    /// Recorre todas las entradas en orden, descomprimiendo cada pagina una
    /// sola vez y manteniendo acotado el consumo de memoria.
    pub fn for_each_entry<F>(&self, mut visitor: F) -> Result<()>
    where
        F: FnMut(usize, &[u8]) -> Result<()>,
    {
        let count = self.entry_count();
        let compact_threshold = 1024 * 1024;
        let mut stream: Vec<u8> = Vec::new();
        let mut base = 0usize;
        let mut next = 0usize;

        for page_index in 0..self.page_count {
            if next >= count {
                break;
            }
            stream.extend_from_slice(&self.decompress_page(page_index)?);
            while next < count {
                let end = self.cumulative[next] as usize;
                if end > base + stream.len() {
                    break;
                }
                let start = self.entry_offset(next);
                visitor(next, &stream[start - base..end - base])?;
                next += 1;
            }
            if next >= count {
                break;
            }
            let keep_from = self.entry_offset(next);
            if keep_from.saturating_sub(base) >= compact_threshold {
                stream.drain(..keep_from - base);
                base = keep_from;
            }
        }

        if next < count {
            let start = self.entry_offset(next);
            let end = self.cumulative[count - 1] as usize;
            return Err(AssetError::TruncatedStream {
                path: self.path.clone(),
                expected: end - start,
                actual: stream.len(),
            });
        }
        Ok(())
    }

    /// Descomprime todas las paginas y comprueba la integridad global.
    pub fn verify(&self) -> VerifyReport {
        let mut produced = 0u64;
        let mut failures = Vec::new();
        for page_index in 0..self.page_count {
            match self.decompress_page(page_index) {
                Ok(bytes) => produced += bytes.len() as u64,
                Err(error) => failures.push((page_index, error.to_string())),
            }
        }
        VerifyReport {
            path: self.path.clone(),
            page_size: self.header.page_size,
            pages: self.page_count,
            expected: u64::from(self.header.total_uncompressed),
            produced,
            failures,
        }
    }
}

fn read_u32(data: &[u8], cursor: &mut usize) -> u32 {
    let value = u32::from_le_bytes(data[*cursor..*cursor + 4].try_into().unwrap());
    *cursor += 4;
    value
}

/// Comprueba la cabecera zlib (CM=8, FCHECK valido).
fn is_zlib_header(page: &[u8]) -> bool {
    if page.len() < 2 {
        return false;
    }
    let cmf = u16::from(page[0]);
    let flg = u16::from(page[1]);
    (cmf & 0x0F) == 8 && ((cmf << 8) | flg) % 31 == 0
}
