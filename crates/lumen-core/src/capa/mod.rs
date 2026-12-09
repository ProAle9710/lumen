pub mod parpadeo;

use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;
use std::path::Path;

/// Tamaños y distancias en píxeles de los params de una capa son píxeles
/// lógicos: la capa los multiplica por `escala_px`. Hoy `escala_px` es siempre
/// 1.0; la ventana aplica la `escala` del usuario renderizando una superficie
/// más pequeña.
pub struct Contexto {
    pub ancho: u32,
    pub alto: u32,
    pub escala_px: f32,
    pub semilla: u64,
}

/// Contrato de una capa. Al construirse no ha pintado nada en el marco: la
/// primera llamada a `actualizar` debe informar de todo lo que dibuja; las
/// siguientes, solo de lo que cambia (posición vieja y nueva, incluido el
/// borde antialias). Las capas deben ser funciones puras del tiempo `t`.
pub trait Capa {
    /// Contribución estática (se pinta una vez en la base). Por defecto nada.
    fn pintar_base(&self, _base: &mut tiny_skia::Pixmap) {}
    /// Instante (s) del próximo cambio visible a partir de t; None = nunca.
    fn proximo_cambio(&self, t: f64) -> Option<f64>;
    /// Avanza el estado a t y añade los rects que cambian (posición vieja y nueva).
    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>);
    /// Pinta los elementos animados que tocan `recorte`. `lienzo` es un pixmap
    /// exactamente del tamaño de `recorte` cuyo píxel (0,0) es el píxel de
    /// pantalla (recorte.x, recorte.y): dibuja con
    /// `Transform::from_translate(-recorte.x, -recorte.y)`. Así el recorte (y
    /// el antialias en sus bordes) es exacto sin máscaras.
    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect);
    /// fps que pide la capa (se limita a fps_max).
    fn fps(&self) -> u32;
}

pub fn construir_capa(def: &CapaDef, ctx: &Contexto, _dir: &Path) -> Result<Box<dyn Capa>, String> {
    match def.tipo.as_str() {
        "parpadeo" => Ok(Box::new(parpadeo::Parpadeo::nueva(def, ctx)?)),
        otro => Err(format!("tipo de capa desconocido: \"{otro}\"")),
    }
}

/// Lee un número (entero o flotante) de los params.
pub fn num(p: &toml::Table, clave: &str, defecto: f64) -> Result<f64, String> {
    match p.get(clave) {
        None => Ok(defecto),
        Some(toml::Value::Float(f)) => Ok(*f),
        Some(toml::Value::Integer(i)) => Ok(*i as f64),
        Some(_) => Err(format!("{clave}: se esperaba un número")),
    }
}

pub fn color(p: &toml::Table, clave: &str, defecto: Color) -> Result<Color, String> {
    match p.get(clave) {
        None => Ok(defecto),
        Some(toml::Value::String(s)) => s.parse().map_err(|e| format!("{clave}: {e}")),
        Some(_) => Err(format!("{clave}: se esperaba un color \"#rrggbb\"")),
    }
}
