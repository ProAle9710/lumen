pub mod color;
pub mod config;
pub mod escena;
pub mod geom;

pub use color::Color;
pub use config::{Config, Orden};
pub use escena::{CapaDef, Escena, Fondo};
pub use geom::{fusionar, Rect};
pub mod archivo;
pub mod capa;
pub mod motor;
pub use motor::Motor;
pub mod rotador;
pub mod texto;
pub use rotador::{mezclar_canal, Rotador};

/// Tamaño máximo de un archivo de escena o config (1 MiB).
pub const MAX_ARCHIVO: u64 = 1 << 20;
