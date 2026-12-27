//! Capa ASCII: rejilla de celdas (carácter, nivel) calculada por un
//! `Generador` por modo; solo se repintan las celdas que cambian.
//!
//! Cada modo vive en su archivo y gestiona sus propios parámetros: declara
//! `CLAVES` (claves TOML propias, para el aviso de desconocidas) y un
//! constructor `nuevo(p, ctx, avisos)`. Para añadir o cambiar un modo solo
//! hay que editar su archivo (ya está registrado en `claves` y `crear`).

use super::{avisar_desconocidas, color, entero_rango, rango2, semilla_efectiva, Capa, Contexto};
// Reexportados para los modos (`use super::*` o rutas explícitas).
#[allow(unused_imports)]
pub(crate) use super::{num_rango, Rng};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;
use crate::texto::Atlas;

mod acuario;
mod aurora;
mod campo;
mod cerebro;
mod ciclico;
mod ciudad;
mod elemental;
mod faro;
mod fuego;
mod hormiga;
mod interferencia;
mod laberinto;
mod lava;
mod lluvia;
mod medusas;
mod newton;
mod nudo;
mod oceano;
mod planeta;
mod plasma;
mod reaccion;
mod saturno;
mod solidos;
mod tormenta;
mod toro;
mod velero;
mod vida;

/// Niveles de brillo (1..=NIVELES; 0 = celda vacía).
pub(crate) const NIVELES: u8 = 8;
/// Tope de celdas: si se supera, la celda crece en múltiplos de 8 px.
const MAX_CELDAS: i64 = 100_000;
/// Tope de longitud de la rampa y del juego de caracteres.
pub(crate) const MAX_CARACTERES: usize = 64;
pub(crate) const RAMPA: &str = " .:-=+*#%@";
/// Máximo de pasos que avanza un generador con estado si el tick salta.
pub(crate) const MAX_SALTO: i64 = 4;
/// Claves TOML comunes a todos los modos.
const CLAVES_COMUNES: &[&str] = &["modo", "escala", "color", "brillo", "fps"];

/// Estado visible de una celda: (carácter ASCII, nivel de brillo).
pub(crate) type Celda = (u8, u8);
pub(crate) const VACIA: Celda = (b' ', 0);

/// Rejilla de celdas en orden de filas (índice = `cy * cols + cx`).
pub(crate) struct Rejilla {
    pub cols: i32,
    pub filas: i32,
    pub celdas: Vec<Celda>,
}

impl Rejilla {
    pub(crate) fn nueva(cols: i32, filas: i32) -> Rejilla {
        Rejilla {
            cols,
            filas,
            celdas: vec![VACIA; (cols * filas) as usize],
        }
    }

    /// Escribe una celda; fuera de la rejilla se ignora. Un nivel 0 o un
    /// espacio dejan la celda vacía; el nivel se acota a 1..=NIVELES.
    #[allow(dead_code)]
    pub(crate) fn set(&mut self, cx: i32, cy: i32, ch: u8, nivel: u8) {
        if cx < 0 || cy < 0 || cx >= self.cols || cy >= self.filas {
            return;
        }
        self.celdas[(cy * self.cols + cx) as usize] = if nivel == 0 || ch == b' ' {
            VACIA
        } else {
            (ch, nivel.min(NIVELES))
        };
    }

    /// Vacía todas las celdas.
    pub(crate) fn limpiar(&mut self) {
        self.celdas.fill(VACIA);
    }
}

/// Datos comunes que recibe el constructor de cada modo.
pub(crate) struct ComunCtx {
    pub cols: i32,
    pub filas: i32,
    /// Semilla ya mezclada para la capa (distinta de la de otras capas).
    pub semilla: u64,
    pub fps: u32,
}

/// Un modo de la capa: calcula la rejilla completa de cada tick.
pub(crate) trait Generador {
    /// Avanza al tick j (j crece; puede saltar) y escribe la rejilla completa.
    fn calcular(&mut self, j: i64, rej: &mut Rejilla);
    /// Si sigue habiendo animación tras el tick j.
    fn anima(&self) -> bool;
}

/// Constructor común de los modos.
pub(crate) type Constructor = fn(&toml::Table, &ComunCtx, &mut Vec<String>) -> Box<dyn Generador>;

/// Pasos (generaciones) que debe avanzar un generador con estado en el tick
/// `j`, dado el último tick calculado: 1 en el primero, 0 si no avanza,
/// `j - ultimo` acotado a `MAX_SALTO` si el tick salta.
#[allow(dead_code)]
pub(crate) fn pasos_a_dar(ultimo: Option<i64>, j: i64) -> u32 {
    match ultimo {
        None => 1,
        Some(u) if j <= u => 0,
        Some(u) => (j - u).min(MAX_SALTO) as u32,
    }
}

/// Claves TOML propias de cada modo (`None` = modo desconocido).
fn claves(modo: &str) -> Option<&'static [&'static str]> {
    Some(match modo {
        "campo" => campo::CLAVES,
        "lluvia" => lluvia::CLAVES,
        "vida" => vida::CLAVES,
        "cerebro" => cerebro::CLAVES,
        "hormiga" => hormiga::CLAVES,
        "elemental" => elemental::CLAVES,
        "ciclico" => ciclico::CLAVES,
        "reaccion" => reaccion::CLAVES,
        "plasma" => plasma::CLAVES,
        "interferencia" => interferencia::CLAVES,
        "toro" => toro::CLAVES,
        "laberinto" => laberinto::CLAVES,
        "nudo" => nudo::CLAVES,
        "saturno" => saturno::CLAVES,
        "medusas" => medusas::CLAVES,
        "faro" => faro::CLAVES,
        "velero" => velero::CLAVES,
        "ciudad" => ciudad::CLAVES,
        "tormenta" => tormenta::CLAVES,
        "aurora" => aurora::CLAVES,
        "newton" => newton::CLAVES,
        "solidos" => solidos::CLAVES,
        "planeta" => planeta::CLAVES,
        "lava" => lava::CLAVES,
        "oceano" => oceano::CLAVES,
        "fuego" => fuego::CLAVES,
        "acuario" => acuario::CLAVES,
        _ => return None,
    })
}

/// Constructor de cada modo (`None` = modo desconocido).
fn constructor(modo: &str) -> Option<Constructor> {
    Some(match modo {
        "campo" => campo::nuevo,
        "lluvia" => lluvia::nuevo,
        "vida" => vida::nuevo,
        "cerebro" => cerebro::nuevo,
        "hormiga" => hormiga::nuevo,
        "elemental" => elemental::nuevo,
        "ciclico" => ciclico::nuevo,
        "reaccion" => reaccion::nuevo,
        "plasma" => plasma::nuevo,
        "interferencia" => interferencia::nuevo,
        "toro" => toro::nuevo,
        "laberinto" => laberinto::nuevo,
        "nudo" => nudo::nuevo,
        "saturno" => saturno::nuevo,
        "medusas" => medusas::nuevo,
        "faro" => faro::nuevo,
        "velero" => velero::nuevo,
        "ciudad" => ciudad::nuevo,
        "tormenta" => tormenta::nuevo,
        "aurora" => aurora::nuevo,
        "newton" => newton::nuevo,
        "solidos" => solidos::nuevo,
        "planeta" => planeta::nuevo,
        "lava" => lava::nuevo,
        "oceano" => oceano::nuevo,
        "fuego" => fuego::nuevo,
        "acuario" => acuario::nuevo,
        _ => return None,
    })
}

pub struct Ascii {
    ancho: i32,
    alto: i32,
    celda: i32,
    cols: i32,
    filas: i32,
    color: Color,
    brillo: (f64, f64),
    fps: u32,
    atlas: Atlas,
    gen: Box<dyn Generador>,
    estado: Vec<Celda>,
    nuevo: Rejilla,
}

pub(crate) fn mezcla(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(crate) fn hash(semilla: u64, a: i64, b: i64, c: i64) -> u64 {
    let mut h = mezcla(semilla ^ 0x9E37_79B9_7F4A_7C15);
    for v in [a, b, c] {
        h = mezcla(h ^ (v as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93));
    }
    h
}

pub(crate) fn unitario(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub(crate) fn suave(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// Celdas por unidad de diseño: 1 hasta 68 filas (1080p con celdas de 16 px)
/// y proporcional por encima. Multiplica lo que se mide en celdas para que
/// ocupe lo mismo en pantalla con celdas más pequeñas.
pub(crate) fn esc_diseno(filas: i32) -> f64 {
    (f64::from(filas) / 68.0).max(1.0)
}

/// Líneas de profundidad del mar: `base` con 68 filas y más con celdas más
/// pequeñas, para que el agua no quede rala. Tope de 2x por el coste.
pub(crate) fn curvas_mar(base: usize, filas: i32) -> usize {
    (base * filas.max(0) as usize / 68).clamp(base, 2 * base)
}

/// Suma `amp * sin(fase + i * paso)` a cada `ys[i]`. Gira el ángulo por
/// recurrencia: evita un seno por columna, lo más caro de los mares.
pub(crate) fn sumar_onda(ys: &mut [f64], amp: f64, fase: f64, paso: f64) {
    let ((mut s, mut c), (ds, dc)) = (fase.sin_cos(), paso.sin_cos());
    for y in ys {
        *y += amp * s;
        (s, c) = (s * dc + c * ds, c * dc - s * ds);
    }
}

/// Ruido de valor 2D en [0, 1] con interpolación smoothstep.
pub(crate) fn ruido(semilla: u64, x: f64, y: f64) -> f64 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (suave(x - ix), suave(y - iy));
    let (ix, iy) = (ix as i64, iy as i64);
    let v = |dx: i64, dy: i64| unitario(hash(semilla, ix + dx, iy + dy, 0));
    let a = v(0, 0) + (v(1, 0) - v(0, 0)) * fx;
    let b = v(0, 1) + (v(1, 1) - v(0, 1)) * fx;
    a + (b - a) * fy
}

/// Dos octavas, normalizado a [0, 1].
pub(crate) fn fractal(semilla: u64, x: f64, y: f64) -> f64 {
    (ruido(semilla, x, y) + 0.5 * ruido(semilla ^ 0x51, x * 2.0 + 17.3, y * 2.0 + 9.1)) / 1.5
}

/// Lee un booleano; si no lo es, avisa y usa el valor por defecto.
pub(crate) fn bool_param(
    p: &toml::Table,
    clave: &str,
    defecto: bool,
    avisos: &mut Vec<String>,
) -> bool {
    match p.get(clave) {
        None => defecto,
        Some(v) => v.as_bool().unwrap_or_else(|| {
            avisos.push(format!("{clave}: se esperaba true/false, se usa {defecto}"));
            defecto
        }),
    }
}

/// Lee `centro` = [x, y] en 0..1; si falta o es inválido (con aviso) usa
/// `defecto`.
pub(crate) fn centro(p: &toml::Table, defecto: (f64, f64), avisos: &mut Vec<String>) -> (f64, f64) {
    let Some(v) = p.get("centro") else {
        return defecto;
    };
    let n = |v: &toml::Value| v.as_float().or(v.as_integer().map(|i| i as f64));
    let valido = v.as_array().and_then(|a| match a.as_slice() {
        [x, y] => match (n(x), n(y)) {
            (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => {
                Some((x, y))
            }
            _ => None,
        },
        _ => None,
    });
    valido.unwrap_or_else(|| {
        avisos.push(format!(
            "centro: se esperaba [x, y] en 0..1, se usa [{}, {}]",
            defecto.0, defecto.1
        ));
        defecto
    })
}

/// Cadena de un param: solo ASCII imprimible (sin espacio salvo que se
/// permita), a lo sumo `MAX_CARACTERES`. Vacía o inválida → el defecto.
pub(crate) fn texto_param(
    p: &toml::Table,
    clave: &str,
    defecto: &str,
    con_espacio: bool,
    avisos: &mut Vec<String>,
) -> Vec<u8> {
    let min = if con_espacio { 0x20 } else { 0x21 };
    let Some(v) = p.get(clave) else {
        return defecto.bytes().collect();
    };
    let Some(s) = v.as_str() else {
        avisos.push(format!(
            "{clave}: se esperaba un texto, se usa \"{defecto}\""
        ));
        return defecto.bytes().collect();
    };
    let limpio: Vec<u8> = s
        .bytes()
        .filter(|b| (min..=0x7E).contains(b))
        .take(MAX_CARACTERES)
        .collect();
    if limpio.len() != s.len() {
        avisos.push(format!(
            "{clave}: se descartan caracteres no ASCII imprimibles o sobrantes (máx. {MAX_CARACTERES})"
        ));
    }
    if limpio.is_empty() {
        avisos.push(format!("{clave} vacío, se usa \"{defecto}\""));
        return defecto.bytes().collect();
    }
    limpio
}
impl Ascii {
    pub fn nueva(def: &CapaDef, ctx: &Contexto, avisos: &mut Vec<String>) -> Result<Ascii, String> {
        let p = &def.params;
        let modo = match p.get("modo") {
            None => "campo",
            Some(toml::Value::String(s)) if claves(s).is_some() => s.as_str(),
            Some(_) => {
                avisos.push("modo: modo desconocido, se usa \"campo\"".into());
                "campo"
            }
        };
        let propias = claves(modo).unwrap_or(&[]);
        let permitidas: Vec<&str> = CLAVES_COMUNES.iter().chain(propias).copied().collect();
        avisar_desconocidas(p, &permitidas, avisos);
        let escala = entero_rango(p, "escala", 2, 1, 8, avisos) as f64;
        let col = color(
            p,
            "color",
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        )?;
        let brillo = rango2(p, "brillo", (0.15, 0.9), 0.0, 1.0, avisos);
        let fps = entero_rango(p, "fps", 10, 1, 60, avisos) as u32;

        let (ancho, alto) = (ctx.ancho.max(1) as i32, ctx.alto.max(1) as i32);
        let mut esc = (escala * ctx.escala_px as f64).round().max(1.0) as i32;
        let dims = |e: i32| {
            let c = 8 * e;
            (((ancho + c - 1) / c) as i64, ((alto + c - 1) / c) as i64)
        };
        while {
            let (c, f) = dims(esc);
            c * f > MAX_CELDAS
        } {
            esc += 1;
        }
        let (cols, filas) = dims(esc);
        let (cols, filas) = (cols as i32, filas as i32);
        let celda = 8 * esc;
        let semilla = semilla_efectiva(ctx.semilla) ^ 0xA5C11;

        let cctx = ComunCtx {
            cols,
            filas,
            semilla,
            fps,
        };
        let crear = constructor(modo).expect("modo ya validado");
        let gen = crear(p, &cctx, avisos);
        let n = (cols * filas) as usize;
        Ok(Ascii {
            ancho,
            alto,
            celda,
            cols,
            filas,
            color: col,
            brillo,
            fps,
            atlas: Atlas::nuevo(esc as u32),
            gen,
            estado: vec![VACIA; n],
            nuevo: Rejilla::nueva(cols, filas),
        })
    }

    /// Índice de tick (misma rejilla que estrellas y polvo).
    fn indice(&self, t: f64) -> i64 {
        (t.max(0.0) * self.fps as f64 + 1e-6).floor() as i64
    }

    fn rect_celda(&self, fx: i32, fy: i32, n: i32) -> Option<Rect> {
        Rect {
            x: fx * self.celda,
            y: fy * self.celda,
            w: (n * self.celda) as u32,
            h: self.celda as u32,
        }
        .recortar(self.ancho as u32, self.alto as u32)
    }
}

impl Capa for Ascii {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        self.gen
            .anima()
            .then(|| (self.indice(t) + 1) as f64 / self.fps as f64)
    }

    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>) {
        let j = self.indice(t);
        self.gen.calcular(j, &mut self.nuevo);
        let nuevo = &self.nuevo.celdas;
        // Tramos horizontales de celdas cambiadas → un rect por tramo.
        for fy in 0..self.filas {
            let fila = (fy * self.cols) as usize;
            let mut fx = 0;
            while fx < self.cols {
                if self.estado[fila + fx as usize] == nuevo[fila + fx as usize] {
                    fx += 1;
                    continue;
                }
                let ini = fx;
                while fx < self.cols && self.estado[fila + fx as usize] != nuevo[fila + fx as usize]
                {
                    fx += 1;
                }
                if let Some(r) = self.rect_celda(ini, fy, fx - ini) {
                    sucio.push(r);
                }
            }
        }
        std::mem::swap(&mut self.estado, &mut self.nuevo.celdas);
    }
    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        let c = self.celda;
        let x0 = (recorte.x.max(0) / c).min(self.cols);
        let y0 = (recorte.y.max(0) / c).min(self.filas);
        let x1 = ((recorte.x as i64 + recorte.w as i64 + c as i64 - 1) / c as i64)
            .clamp(0, self.cols as i64) as i32;
        let y1 = ((recorte.y as i64 + recorte.h as i64 + c as i64 - 1) / c as i64)
            .clamp(0, self.filas as i64) as i32;
        for fy in y0..y1 {
            for fx in x0..x1 {
                let (ch, nivel) = self.estado[(fy * self.cols + fx) as usize];
                if nivel == 0 {
                    continue;
                }
                let k = (nivel - 1) as f64 / (NIVELES - 1) as f64;
                let b = self.brillo.0 + (self.brillo.1 - self.brillo.0) * k;
                let alfa = (b * self.color.a as f64).round().clamp(0.0, 255.0) as u8;
                self.atlas.pintar_glifo(
                    lienzo,
                    recorte,
                    fx * c,
                    fy * c,
                    ch,
                    [self.color.r, self.color.g, self.color.b, alfa],
                );
            }
        }
    }

    fn fps(&self) -> u32 {
        self.fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sumar_onda_equivale_al_seno() {
        let mut ys = vec![1.0; 2000];
        sumar_onda(&mut ys, 0.7, 3.1, -0.043);
        for (i, y) in ys.iter().enumerate() {
            let real = 1.0 + 0.7 * (3.1 - 0.043 * i as f64).sin();
            assert!((y - real).abs() < 1e-9, "columna {i}: {y} y {real}");
        }
    }

    fn capa(extra: &str) -> Ascii {
        let e = crate::Escena::desde_str(&format!("[[capa]]\ntipo = \"ascii\"\n{extra}")).unwrap();
        let ctx = Contexto {
            ancho: 320,
            alto: 180,
            escala_px: 1.0,
            semilla: 5,
        };
        Ascii::nueva(&e.capas[0], &ctx, &mut Vec::new()).unwrap()
    }

    #[test]
    fn campo_es_funcion_pura_del_tick() {
        let mut a = capa("");
        let mut b = capa("");
        a.actualizar(0.0, &mut Vec::new());
        a.actualizar(3.0, &mut Vec::new());
        b.actualizar(3.04, &mut Vec::new());
        assert_eq!(a.estado, b.estado);
        assert!(a.estado.iter().any(|c| c.1 > 0), "campo vacío");
    }

    #[test]
    fn lluvia_tiene_gotas_y_cabeza_brillante() {
        let mut a = capa("modo = \"lluvia\"\ndensidad = 0.5\n");
        a.actualizar(7.0, &mut Vec::new());
        assert!(a.estado.iter().any(|c| c.1 == NIVELES));
        assert!(a.estado.iter().all(|c| c.1 == 0 || c.0.is_ascii_graphic()));
    }

    #[test]
    fn parametros_se_filtran() {
        let mut av = Vec::new();
        let p: toml::Table = "r = \"ab\\u00e9 c\"".parse().unwrap();
        assert_eq!(texto_param(&p, "r", "x", false, &mut av), b"abc");
        assert_eq!(av.len(), 1);
    }
}

#[cfg(test)]
mod medida {
    use super::*;
    #[test]
    #[ignore]
    fn celdas_cambiadas() {
        for extra in ["", "modo = \"lluvia\"\n"] {
            let e =
                crate::Escena::desde_str(&format!("[[capa]]\ntipo = \"ascii\"\n{extra}")).unwrap();
            let ctx = Contexto {
                ancho: 1920,
                alto: 1080,
                escala_px: 1.0,
                semilla: 5,
            };
            let mut a = Ascii::nueva(&e.capas[0], &ctx, &mut Vec::new()).unwrap();
            a.actualizar(0.0, &mut Vec::new());
            let (mut cam, mut vis) = (0usize, 0usize);
            for i in 1..=100 {
                let ant = a.estado.clone();
                a.actualizar(i as f64 * 0.1, &mut Vec::new());
                cam += ant.iter().zip(&a.estado).filter(|(x, y)| x != y).count();
                vis += a.estado.iter().filter(|c| c.1 > 0).count();
            }
            println!(
                "{extra:?}: celdas cambiadas/tick {:.1}% visibles {:.1}%",
                100.0 * cam as f64 / 100.0 / a.estado.len() as f64,
                100.0 * vis as f64 / 100.0 / a.estado.len() as f64
            );
        }
    }
}
