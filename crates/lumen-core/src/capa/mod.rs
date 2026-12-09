pub mod ascii;
pub mod estrellas;
pub mod onda;
pub mod parpadeo;
pub mod polvo;
pub mod svg;

use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;
use std::path::Path;

/// Los tamaños y distancias en píxeles de los params de una capa son píxeles
/// lógicos: la capa los multiplica por `escala_px`. `escala_px` es el factor
/// entre píxeles lógicos y píxeles del lienzo (p. ej. 0.5 si se renderiza a
/// media resolución). Hoy los binarios pasan 1.0: la ventana aplica la `escala`
/// del usuario renderizando una superficie más pequeña con sus px lógicos.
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

/// Tope duro de elementos por capa (`cantidad`).
pub const MAX_CANTIDAD: i64 = 5000;

/// Construye una capa. Los avisos de los params (claves desconocidas, valores
/// fuera de rango) se añaden a `avisos` con el prefijo de la capa.
pub fn construir_capa(
    def: &CapaDef,
    ctx: &Contexto,
    dir: &Path,
    avisos: &mut Vec<String>,
) -> Result<Box<dyn Capa>, String> {
    let mut locales = Vec::new();
    let r: Result<Box<dyn Capa>, String> = match def.tipo.as_str() {
        "ascii" => {
            ascii::Ascii::nueva(def, ctx, &mut locales).map(|c| Box::new(c) as Box<dyn Capa>)
        }
        "parpadeo" => {
            parpadeo::Parpadeo::nueva(def, ctx, &mut locales).map(|c| Box::new(c) as Box<dyn Capa>)
        }
        "estrellas" => estrellas::Estrellas::nueva(def, ctx, &mut locales)
            .map(|c| Box::new(c) as Box<dyn Capa>),
        "onda" => onda::Onda::nueva(def, ctx, &mut locales).map(|c| Box::new(c) as Box<dyn Capa>),
        "polvo" => {
            polvo::Polvo::nueva(def, ctx, &mut locales).map(|c| Box::new(c) as Box<dyn Capa>)
        }
        "svg" => svg::Svg::nueva(def, ctx, dir, &mut locales).map(|c| Box::new(c) as Box<dyn Capa>),
        otro => Err(format!("tipo de capa desconocido: \"{otro}\"")),
    };
    avisos.extend(
        locales
            .into_iter()
            .map(|a| format!("capa \"{}\": {a}", def.tipo)),
    );
    r
}

/// Generador pseudoaleatorio determinista (splitmix64).
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(semilla: u64) -> Rng {
        Rng(semilla)
    }

    pub(crate) fn sig(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniforme en [0, 1).
    pub(crate) fn f64(&mut self) -> f64 {
        (self.sig() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniforme en [a, b].
    pub(crate) fn entre(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f64()
    }
}

/// Semilla efectiva: la pedida si no es 0; si no, una aleatoria (hora actual).
pub(crate) fn semilla_efectiva(pedida: u64) -> u64 {
    if pedida != 0 {
        return pedida;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678)
        | 1
}

/// Como `num`, pero ajusta a [min, max] y avisa si se sale.
pub fn num_rango(
    p: &toml::Table,
    clave: &str,
    defecto: f64,
    min: f64,
    max: f64,
    avisos: &mut Vec<String>,
) -> f64 {
    let v = num(p, clave, defecto, avisos);
    let aj = v.clamp(min, max);
    if aj != v {
        avisos.push(format!(
            "{clave} = {v} fuera de rango ({min}–{max}), se usa {aj}"
        ));
    }
    aj
}

/// Rect entero que contiene el círculo (cx, cy, r) con `margen` px de holgura
/// (cubre el borde antialias).
pub(crate) fn rect_circulo(cx: f32, cy: f32, r: f32, margen: f32) -> Rect {
    let x0 = (cx - r - margen).floor();
    let y0 = (cy - r - margen).floor();
    let x1 = (cx + r + margen).ceil();
    let y1 = (cy + r + margen).ceil();
    Rect {
        x: x0 as i32,
        y: y0 as i32,
        w: (x1 - x0).max(0.0) as u32,
        h: (y1 - y0).max(0.0) as u32,
    }
}

/// Pinta un círculo con antialias. Se rasteriza en un sprite que lo contiene
/// entero (sin depender del recorte) y se compone con un desplazamiento
/// entero: tiny-skia recorta las curvas en el borde del pixmap y eso cambiaría
/// algún píxel del borde respecto al render completo.
pub(crate) fn pintar_circulo(
    lienzo: &mut tiny_skia::Pixmap,
    recorte: &Rect,
    cx: f32,
    cy: f32,
    r: f32,
    rgba: [u8; 4],
) {
    let caja = rect_circulo(cx, cy, r, 1.0);
    let Some(size) = tiny_skia::IntSize::from_wh(caja.w, caja.h) else {
        return;
    };
    let Some(path) = tiny_skia::PathBuilder::from_circle(cx, cy, r) else {
        return;
    };
    // Buffer reutilizado entre llamadas: se pone a cero solo el área necesaria.
    let mut buf = SPRITE.with(|b| std::mem::take(&mut *b.borrow_mut()));
    buf.clear();
    buf.resize(caja.w as usize * caja.h as usize * 4, 0);
    if let Some(mut sprite) = tiny_skia::Pixmap::from_vec(buf, size) {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let t = tiny_skia::Transform::from_translate(-caja.x as f32, -caja.y as f32);
        sprite.fill_path(&path, &paint, tiny_skia::FillRule::Winding, t, None);
        lienzo.draw_pixmap(
            caja.x - recorte.x,
            caja.y - recorte.y,
            sprite.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        let buf = sprite.take();
        SPRITE.with(|b| *b.borrow_mut() = buf);
    }
}

thread_local! {
    static SPRITE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Lee un número (entero o flotante). Si falta, usa `defecto` sin avisar; si
/// no es número o no es finito, avisa y usa `defecto`.
pub fn num(p: &toml::Table, clave: &str, defecto: f64, avisos: &mut Vec<String>) -> f64 {
    let v = match p.get(clave) {
        None => return defecto,
        Some(toml::Value::Float(f)) => *f,
        Some(toml::Value::Integer(i)) => *i as f64,
        Some(_) => {
            avisos.push(format!("{clave}: se esperaba un número, se usa {defecto}"));
            return defecto;
        }
    };
    if v.is_finite() {
        v
    } else {
        avisos.push(format!("{clave}: valor no finito, se usa {defecto}"));
        defecto
    }
}

/// Entero (también un flotante entero) ajustado a `min..=max`, con aviso.
pub fn entero_rango(
    p: &toml::Table,
    clave: &str,
    defecto: i64,
    min: i64,
    max: i64,
    avisos: &mut Vec<String>,
) -> i64 {
    let v = match p.get(clave) {
        None => return defecto,
        Some(toml::Value::Integer(i)) => *i,
        Some(toml::Value::Float(f)) if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
            *f as i64
        }
        Some(_) => {
            avisos.push(format!("{clave}: se esperaba un entero, se usa {defecto}"));
            return defecto;
        }
    };
    let aj = v.clamp(min, max);
    if aj != v {
        avisos.push(format!(
            "{clave} = {v} fuera de rango ({min}–{max}), se usa {aj}"
        ));
    }
    aj
}

/// Par `[a, b]` de números: si a > b se intercambian y cada uno se ajusta a
/// `min..=max`, con aviso. Un valor mal formado usa `defecto`.
pub fn rango2(
    p: &toml::Table,
    clave: &str,
    defecto: (f64, f64),
    min: f64,
    max: f64,
    avisos: &mut Vec<String>,
) -> (f64, f64) {
    let Some(v) = p.get(clave) else {
        return defecto;
    };
    let par = v.as_array().filter(|a| a.len() == 2).and_then(|a| {
        let f = |x: &toml::Value| match x {
            toml::Value::Float(f) if f.is_finite() => Some(*f),
            toml::Value::Integer(i) => Some(*i as f64),
            _ => None,
        };
        Some((f(&a[0])?, f(&a[1])?))
    });
    let Some((mut a, mut b)) = par else {
        avisos.push(format!(
            "{clave}: se esperaba [min, max] de números, se usa {defecto:?}"
        ));
        return defecto;
    };
    if a > b {
        avisos.push(format!("{clave}: min > max, se intercambian"));
        std::mem::swap(&mut a, &mut b);
    }
    let (ca, cb) = (a.clamp(min, max), b.clamp(min, max));
    if (ca, cb) != (a, b) {
        avisos.push(format!(
            "{clave} fuera de rango ({min}–{max}), se ajusta a [{ca}, {cb}]"
        ));
    }
    (ca, cb)
}

/// Avisa de las claves de `p` que no están en `conocidas`.
pub fn avisar_desconocidas(p: &toml::Table, conocidas: &[&str], avisos: &mut Vec<String>) {
    for k in p.keys() {
        if !conocidas.contains(&k.as_str()) {
            avisos.push(format!("parámetro desconocido \"{k}\" (se ignora)"));
        }
    }
}

pub fn color(p: &toml::Table, clave: &str, defecto: Color) -> Result<Color, String> {
    match p.get(clave) {
        None => Ok(defecto),
        Some(toml::Value::String(s)) => s.parse().map_err(|e| format!("{clave}: {e}")),
        Some(_) => Err(format!("{clave}: se esperaba un color \"#rrggbb\"")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabla(s: &str) -> toml::Table {
        s.parse().unwrap()
    }

    #[test]
    fn num_rechaza_no_finitos() {
        let mut av = Vec::new();
        let t = tabla("a = nan\nb = inf\nc = -inf\nd = 3\ne = \"x\"");
        assert_eq!(num(&t, "a", 1.0, &mut av), 1.0);
        assert_eq!(num(&t, "b", 2.0, &mut av), 2.0);
        assert_eq!(num(&t, "c", 3.0, &mut av), 3.0);
        assert_eq!(num(&t, "d", 0.0, &mut av), 3.0);
        assert_eq!(num(&t, "e", 4.0, &mut av), 4.0);
        assert_eq!(num(&t, "falta", 5.0, &mut av), 5.0);
        assert_eq!(av.len(), 4);
    }

    #[test]
    fn entero_rango_ajusta_y_avisa() {
        let mut av = Vec::new();
        let t = tabla("n = 99999999999\nm = -4\nf = 7.0\ng = 2.5");
        assert_eq!(entero_rango(&t, "n", 10, 0, MAX_CANTIDAD, &mut av), 5000);
        assert_eq!(entero_rango(&t, "m", 10, 0, MAX_CANTIDAD, &mut av), 0);
        assert_eq!(entero_rango(&t, "f", 10, 0, MAX_CANTIDAD, &mut av), 7);
        assert_eq!(entero_rango(&t, "g", 10, 0, MAX_CANTIDAD, &mut av), 10);
        assert_eq!(av.len(), 3);
    }

    #[test]
    fn rango2_intercambia_ajusta_y_rechaza() {
        let mut av = Vec::new();
        let t = tabla("a = [2.0, 1.0]\nb = [0, 1e30]\nc = [1, 2, 3]\nd = [nan, 1.0]");
        assert_eq!(rango2(&t, "a", (0.0, 9.0), 0.0, 10.0, &mut av), (1.0, 2.0));
        assert_eq!(rango2(&t, "b", (0.0, 9.0), 0.0, 10.0, &mut av), (0.0, 10.0));
        assert_eq!(rango2(&t, "c", (0.5, 9.0), 0.0, 10.0, &mut av), (0.5, 9.0));
        assert_eq!(rango2(&t, "d", (0.7, 9.0), 0.0, 10.0, &mut av), (0.7, 9.0));
        assert_eq!(av.len(), 4);
    }

    #[test]
    fn desconocidas_se_avisan() {
        let mut av = Vec::new();
        avisar_desconocidas(&tabla("x = 1\nzzz = 2"), &["x"], &mut av);
        assert_eq!(av.len(), 1);
        assert!(av[0].contains("zzz"));
    }
}
