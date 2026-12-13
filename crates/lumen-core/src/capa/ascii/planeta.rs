//! Modo `planeta`: esfera que rota sobre un eje inclinado, con continentes y
//! océanos de ruido fractal, nubes que se desplazan algo más rápido, luz
//! lateral con terminador suave (la cara nocturna queda casi vacía) y un
//! borde de atmósfera tenue. Las celdas son cuadradas.
//!
//! El relieve y las nubes se precalculan una vez en texturas (longitud ×
//! latitud) a partir de ruido en el espacio 3D de la esfera (sin costura en
//! la longitud 0/2π); cada tick solo gira el planeta y consulta las texturas:
//! función pura del tiempo, sin estado.

use super::{fractal, num_rango, suave, texto_param, ComunCtx, Generador, Rejilla, NIVELES};
use std::f64::consts::{PI, TAU};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "radio",
    "centro",
    "velocidad",
    "nubes",
    "rampa_tierra",
    "rampa_mar",
];

const RAMPA_TIERRA: &str = "-=+*#%@";
const RAMPA_MAR: &str = ".,:;";
/// Caracteres de las nubes, de menos a más densas.
const RAMPA_NUBES: &[u8] = b"-~=";
/// Textura: columnas (longitud) y filas (latitud).
const TEX_W: usize = 320;
const TEX_H: usize = 160;
/// Inclinación del eje respecto a la vertical de pantalla (23°) y cabeceo
/// hacia el espectador, en radianes.
const INCLINACION: f64 = 23.0 * PI / 180.0;
const CABECEO: f64 = 0.28;
/// Fracción de la superficie que es océano.
const FRAC_MAR: f64 = 0.62;
/// Las nubes giran esta vez más rápido que la superficie.
const VEL_NUBES: f64 = 1.35;
/// Grosor de la atmósfera, en celdas.
const GROSOR_ATM: f64 = 2.2;
/// Luz (hacia la fuente; z hacia el espectador), normalizada al usarla.
const LUZ: [f64; 3] = [-0.8, 0.3, 0.55];

type V3 = [f64; 3];

struct Planeta {
    fps: u32,
    vel: f64,
    nubes: bool,
    rampa_tierra: Vec<u8>,
    rampa_mar: Vec<u8>,
    cx: f64,
    cy: f64,
    /// Radio en celdas.
    r: f64,
    /// Matriz fija vista → cuerpo (deshace la inclinación y el cabeceo).
    base: [V3; 3],
    luz: V3,
    /// Vector a medio camino entre la luz y el espectador (brillo del mar).
    medio: V3,
    /// Altura normalizada: < 0 mar (−1..0 profundidad), > 0 tierra (0..1).
    relieve: Vec<f32>,
    nube: Vec<f32>,
}

fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Ruido fractal 3D sin costuras: mezcla de tres proyecciones 2D con pesos
/// q_i² (suman 1 en la esfera unidad).
fn ruido3(semilla: u64, q: V3, f: f64, ky: f64) -> f64 {
    let (wx, wy, wz) = (q[0] * q[0], q[1] * q[1], q[2] * q[2]);
    wx * fractal(semilla, q[1] * f * ky, q[2] * f)
        + wy * fractal(semilla ^ 0xA1, q[0] * f + 5.2, q[2] * f)
        + wz * fractal(semilla ^ 0xB2, q[0] * f, q[1] * f * ky + 9.7)
}

/// Rellena una textura de ruido sobre la esfera (longitud × latitud); `ky` > 1
/// comprime el ruido en latitud (formas alargadas en longitud, como bandas).
fn textura(semilla: u64, f: f64, ky: f64) -> Vec<f64> {
    let mut t = Vec::with_capacity(TEX_W * TEX_H);
    for fy in 0..TEX_H {
        let lat = ((fy as f64 + 0.5) / TEX_H as f64 - 0.5) * PI;
        let (sl, cl) = lat.sin_cos();
        for fx in 0..TEX_W {
            let lon = (fx as f64 + 0.5) / TEX_W as f64 * TAU;
            let q = [cl * lon.cos(), sl, cl * lon.sin()];
            t.push(ruido3(semilla, q, f, ky));
        }
    }
    t
}

/// Consulta bilineal (periódica en longitud) en la textura.
fn muestra(tex: &[f32], q: V3) -> f64 {
    let lon = q[2].atan2(q[0]);
    let lat = q[1].clamp(-1.0, 1.0).asin();
    let u = (lon / TAU).rem_euclid(1.0) * TEX_W as f64 - 0.5;
    let v = ((lat / PI + 0.5) * TEX_H as f64 - 0.5).clamp(0.0, (TEX_H - 1) as f64);
    let (u0, v0) = (u.floor(), v.floor());
    let (fu, fv) = (u - u0, v - v0);
    let x0 = (u0 as i64).rem_euclid(TEX_W as i64) as usize;
    let x1 = (x0 + 1) % TEX_W;
    let y0 = v0 as usize;
    let y1 = (y0 + 1).min(TEX_H - 1);
    let t = |x: usize, y: usize| tex[y * TEX_W + x] as f64;
    let a = t(x0, y0) + (t(x1, y0) - t(x0, y0)) * fu;
    let b = t(x0, y1) + (t(x1, y1) - t(x0, y1)) * fu;
    a + (b - a) * fv
}

/// Gira `v` alrededor del eje y del cuerpo.
fn giro_y(v: V3, ang: f64) -> V3 {
    let (s, c) = ang.sin_cos();
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// Lee `centro` = [x, y] en 0..1 (por defecto [0.5, 0.5]) con aviso.
fn centro(p: &toml::Table, avisos: &mut Vec<String>) -> (f64, f64) {
    let aviso = "centro: se esperaba [x, y] en 0..1, se usa [0.5, 0.5]";
    let Some(v) = p.get("centro") else {
        return (0.5, 0.5);
    };
    let n = |v: &toml::Value| v.as_float().or(v.as_integer().map(|i| i as f64));
    match v.as_array() {
        Some(a) if a.len() == 2 => match (n(&a[0]), n(&a[1])) {
            (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => (x, y),
            _ => {
                avisos.push(aviso.into());
                (0.5, 0.5)
            }
        },
        _ => {
            avisos.push(aviso.into());
            (0.5, 0.5)
        }
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let radio = num_rango(p, "radio", 0.38, 0.02, 1.0, avisos);
    let (fx, fy) = centro(p, avisos);
    let nubes = match p.get("nubes") {
        None => true,
        Some(v) => v.as_bool().unwrap_or_else(|| {
            avisos.push("nubes: se esperaba true o false, se usa true".into());
            true
        }),
    };

    // Relieve: se normaliza para que el mar ocupe FRAC_MAR de la superficie.
    let alt = textura(ctx.semilla, 2.0, 1.0);
    let mut orden = alt.clone();
    orden.sort_by(|a, b| a.total_cmp(b));
    let umbral = orden[((orden.len() - 1) as f64 * FRAC_MAR) as usize];
    let (min, max) = (orden[0], orden[orden.len() - 1]);
    let relieve = alt
        .iter()
        .map(|&a| {
            if a < umbral {
                ((a - umbral) / (umbral - min).max(1e-9)) as f32
            } else {
                ((a - umbral) / (max - umbral).max(1e-9)) as f32
            }
        })
        .collect();
    // Nubes: se normalizan a 0..1 (el resto lo decide el umbral al pintar).
    let nb = textura(ctx.semilla ^ 0x5EED, 2.4, 3.2);
    let (nmin, nmax) = nb
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    let nube = nb
        .iter()
        .map(|&a| ((a - nmin) / (nmax - nmin).max(1e-9)) as f32)
        .collect();

    // Vista → cuerpo: Rz(-inclinación) y luego Rx(-cabeceo).
    let (sz, cz) = INCLINACION.sin_cos();
    let (sx, cx) = CABECEO.sin_cos();
    let rz = [[cz, sz, 0.0], [-sz, cz, 0.0], [0.0, 0.0, 1.0]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cx, sx], [0.0, -sx, cx]];
    let mut base = [[0.0; 3]; 3];
    for (i, fila) in base.iter_mut().enumerate() {
        for (j, v) in fila.iter_mut().enumerate() {
            *v = (0..3).map(|k| rx[i][k] * rz[k][j]).sum();
        }
    }
    let luz = norm(LUZ);
    Box::new(Planeta {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.12, 0.0, 10.0, avisos),
        nubes,
        rampa_tierra: texto_param(p, "rampa_tierra", RAMPA_TIERRA, false, avisos),
        rampa_mar: texto_param(p, "rampa_mar", RAMPA_MAR, false, avisos),
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        r: radio * ctx.filas as f64,
        base,
        luz,
        medio: norm([luz[0], luz[1], luz[2] + 1.0]),
        relieve,
        nube,
    })
}

/// Posición en una rampa según f (0..1) y nivel de brillo entre `n0` y `n1`.
fn elegir(rampa: &[u8], f: f64, n0: f64, n1: f64) -> (u8, u8) {
    let f = f.clamp(0.0, 1.0);
    let idx = ((f * rampa.len() as f64) as usize).min(rampa.len() - 1);
    let nivel = (n0 + (n1 - n0) * f).round().clamp(1.0, NIVELES as f64) as u8;
    (rampa[idx], nivel)
}

impl Generador for Planeta {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let giro = t * self.vel;
        rej.limpiar();
        let margen = self.r + GROSOR_ATM + 1.0;
        let x0 = ((self.cx - margen).floor() as i32).max(0);
        let x1 = ((self.cx + margen).ceil() as i32).min(rej.cols - 1);
        let y0 = ((self.cy - margen).floor() as i32).max(0);
        let y1 = ((self.cy + margen).ceil() as i32).min(rej.filas - 1);
        let atm = GROSOR_ATM / self.r;
        for fy in y0..=y1 {
            for fx in x0..=x1 {
                let dx = (fx as f64 + 0.5 - self.cx) / self.r;
                let dy = (self.cy - fy as f64 - 0.5) / self.r;
                let r2 = dx * dx + dy * dy;
                if r2 > (1.0 + atm) * (1.0 + atm) {
                    continue;
                }
                if r2 > 1.0 {
                    // Atmósfera: halo tenue, solo del lado iluminado.
                    let r = r2.sqrt();
                    let glow = 1.0 - (r - 1.0) / atm;
                    let borde = [dx / r, dy / r, 0.0];
                    let lado = ((dot(borde, self.luz) + 0.25) / 0.8).clamp(0.0, 1.0);
                    let a = glow * suave(lado);
                    if a > 0.2 {
                        rej.set(
                            fx,
                            fy,
                            if a > 0.55 { b':' } else { b'.' },
                            1 + (a > 0.55) as u8,
                        );
                    }
                    continue;
                }
                let p = [dx, dy, (1.0 - r2).sqrt()];
                let d = dot(p, self.luz);
                // Día suave: 0 pasado el terminador, 1 bien iluminado.
                let dia = suave(((d + 0.06) / 0.6).clamp(0.0, 1.0));
                if dia < 0.05 {
                    // Lado nocturno: solo un contorno muy tenue del limbo.
                    if r2 > 0.95 && (fx + 2 * fy) % 4 == 0 {
                        rej.set(fx, fy, b'.', 1);
                    }
                    continue;
                }
                // Vista → cuerpo y giro de la superficie / de las nubes.
                let u = [
                    dot(self.base[0], p),
                    dot(self.base[1], p),
                    dot(self.base[2], p),
                ];
                let q = giro_y(u, -giro);
                let h = muestra(&self.relieve, q);
                let hielo = q[1].abs() > 0.88 + 0.05 * h.clamp(-1.0, 1.0);
                let (mut ch, mut nivel);
                if h > 0.0 || hielo {
                    // Tierra: más densa cuanto más alta; el hielo, la que más.
                    let alto = if hielo { 1.0 } else { h.sqrt() };
                    let f = dia * (0.3 + 0.55 * alto);
                    if f < 0.1 {
                        continue;
                    }
                    (ch, nivel) = elegir(&self.rampa_tierra, f, 3.0, NIVELES as f64 - 1.0);
                } else {
                    // Mar: tenue; más claro hacia la orilla, con un brillo especular.
                    let someras = 1.0 + h.max(-1.0);
                    let espec = dot(p, self.medio).max(0.0).powi(48);
                    let f = dia * (0.14 + 0.2 * someras) + 0.7 * espec * dia;
                    if f < 0.07 {
                        continue;
                    }
                    (ch, nivel) = elegir(&self.rampa_mar, f / 0.6, 1.0, 4.0);
                }
                if self.nubes {
                    let qc = giro_y(u, -giro * VEL_NUBES);
                    let c = muestra(&self.nube, qc);
                    let dens = suave(((c - 0.62) / 0.2).clamp(0.0, 1.0)) * dia;
                    if dens > 0.22 {
                        let (c2, n2) =
                            elegir(RAMPA_NUBES, (dens - 0.22) / 0.7, 5.0, NIVELES as f64);
                        ch = c2;
                        nivel = n2;
                    }
                }
                rej.set(fx, fy, ch, nivel);
            }
        }
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 10,
        };
        let p: toml::Table = extra.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen_con(""), gen_con(""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        // Las esquinas quedan vacías.
        assert_eq!(ra.celdas[0].1, 0);
    }

    #[test]
    fn gira_y_sin_nubes_cambia() {
        let (mut a, mut b) = (gen_con(""), gen_con("nubes = false"));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        a.calcular(0, &mut ra);
        b.calcular(0, &mut rb);
        assert_ne!(ra.celdas, rb.celdas);
        let antes = rb.celdas.clone();
        b.calcular(100, &mut rb);
        assert_ne!(antes, rb.celdas);
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con("");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("planeta: {:?} por tick", t0.elapsed() / 300);
    }
}
