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
