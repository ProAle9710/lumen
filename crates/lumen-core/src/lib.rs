pub mod color;
pub mod config;
pub mod escena;
pub mod geom;

pub use color::Color;
pub use config::{Config, Orden};
pub use escena::{CapaDef, Escena, Fondo};
pub use geom::{fusionar, Rect};
pub mod capa;
pub mod motor;
pub use motor::Motor;

/// Tamaño máximo de un archivo de escena o config (1 MiB).
pub const MAX_ARCHIVO: u64 = 1 << 20;

pub(crate) fn limite_tamano(ruta: &std::path::Path) -> Result<(), String> {
    match std::fs::metadata(ruta) {
        Ok(m) if m.len() > MAX_ARCHIVO => {
            Err(format!("{} supera 1 MiB, se ignora", ruta.display()))
        }
        _ => Ok(()),
    }
}
