//! Lectura y parseo de solo lectura de los assets de
//! *The Amazing Spider-Man* (2012, Beenox).
//!
//! El punto de entrada principal es [`pkz::PkzArchive`], que implementa el
//! contenedor paginado `0xBABEB1B0`. Los modulos [`dds`] y [`catalog`]
//! trabajan sobre entradas ya descomprimidas.

pub mod catalog;
pub mod dds;
pub mod error;
pub mod glb;
pub mod material;
pub mod mesh;
pub mod pkz;
pub mod skeleton;

pub use error::{AssetError, Result};
