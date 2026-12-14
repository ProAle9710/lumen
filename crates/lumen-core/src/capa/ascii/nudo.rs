//! Modo `nudo`: nudo de trébol 3D (tubo de sección circular que sigue la
//! curva x = sin t + 2 sin 2t, y = cos t − 2 cos 2t, z = −sin 3t) que gira
//! despacio en dos ejes, con z-buffer por celda y luminancia → rampa. Las
//! celdas son cuadradas: sin corrección de aspecto. La curva y su marco de
//! Frenet se precalculan en `nuevo`; cada tick solo gira. Función pura del
//! tiempo: sin estado.

use super::{centro, num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["radio", "centro", "velocidad", "tubo", "rampa"];

const RAMPA_NUDO: &str = ".,-~:;=!*#$@";
/// Distancia de la cámara (unidades de la curva).
const K2: f64 = 30.0;
/// Luz fija (y arriba, z hacia dentro de la pantalla), ya normalizada abajo.
const LUZ: [f64; 3] = [-0.3, 0.6, -0.75];

type V3 = [f64; 3];

/// Punto de la curva con la base (n, b) de la sección del tubo.
struct Punto {
    c: V3,
    n: V3,
    b: V3,
}

struct Nudo {
    fps: u32,
    vel: f64,
    rampa: Vec<u8>,
    cx: f64,
    cy: f64,
    k1: f64,
    tubo: f64,
    luz: V3,
    puntos: Vec<Punto>,
    /// Senos y cosenos precalculados de la sección del tubo.
    seccion: Vec<(f64, f64)>,
    zbuf: Vec<f64>,
    lum: Vec<f64>,
}

fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn cruz(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Curva del trébol, su derivada y su segunda derivada en `t`.
fn trebol(t: f64) -> (V3, V3, V3) {
    let c = [
        t.sin() + 2.0 * (2.0 * t).sin(),
        t.cos() - 2.0 * (2.0 * t).cos(),
        -(3.0 * t).sin(),
    ];
    let d1 = [
        t.cos() + 4.0 * (2.0 * t).cos(),
        -t.sin() + 4.0 * (2.0 * t).sin(),
        -3.0 * (3.0 * t).cos(),
    ];
    let d2 = [
        -t.sin() - 8.0 * (2.0 * t).sin(),
        -t.cos() + 8.0 * (2.0 * t).cos(),
        9.0 * (3.0 * t).sin(),
    ];
    (c, d1, d2)
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let radio = num_rango(p, "radio", 0.35, 0.02, 1.0, avisos);
    let tubo = num_rango(p, "tubo", 0.42, 0.15, 0.8, avisos);
    let (fx, fy) = centro(p, (0.5, 0.45), avisos);
    // Radio exterior en celdas: radio × alto.
    let r_celdas = radio * ctx.filas as f64;
    // Alcance máximo de la curva respecto al centro (para encajar el tamaño).
    let alcance = (0..720)
        .map(|i| {
            let c = trebol(TAU * i as f64 / 720.0).0;
            (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
        })
        .fold(0.0, f64::max)
        + tubo;
    let k1 = r_celdas * K2 / alcance;
    // Celdas por unidad de curva (aprox.) para dimensionar el muestreo.
    let escala = r_celdas / alcance;
    let largo = 40.0;
    let n_curva = ((largo * escala / 0.3).ceil() as usize).clamp(240, 6000);
    let n_sec = ((TAU * tubo * escala / 0.3).ceil() as usize).clamp(12, 240);

    let puntos = (0..n_curva)
        .map(|i| {
            let (c, d1, d2) = trebol(TAU * i as f64 / n_curva as f64);
            let tg = norm(d1);
            // Binormal (d1 × d2) y normal (b × t): marco de Frenet; el trébol
            // tiene curvatura no nula en todo su recorrido.
            let b = norm(cruz(d1, d2));
            let n = cruz(b, tg);
            Punto { c, n, b }
        })
        .collect();
    let seccion = (0..n_sec)
        .map(|i| (TAU * i as f64 / n_sec as f64).sin_cos())
        .collect();
    let n = (ctx.cols * ctx.filas) as usize;
    Box::new(Nudo {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.35, 0.0, 10.0, avisos),
        rampa: texto_param(p, "rampa", RAMPA_NUDO, true, avisos),
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        k1,
        tubo,
        luz: norm(LUZ),
        puntos,
        seccion,
        zbuf: vec![0.0; n],
        lum: vec![0.0; n],
    })
}

impl Generador for Nudo {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        // Giro en el plano del nudo (roll, lento) y un balanceo suave en los
        // otros dos ejes: los tres lóbulos se ven casi siempre de frente.
        let (sr, cr) = (t * self.vel * 0.5).sin_cos();
        let (sy, cy) = (0.42 * (t * self.vel * 0.7).sin()).sin_cos();
        let (sp, cp) = (0.32 * (t * self.vel * 0.5 + 0.7).sin()).sin_cos();
        // M = Rx(pitch) · Ry(yaw) · Rz(roll)
        let rz = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let mul = |a: &[V3; 3], b: &[V3; 3]| -> [V3; 3] {
            let mut r = [[0.0; 3]; 3];
            for (i, fila) in r.iter_mut().enumerate() {
                for (j, v) in fila.iter_mut().enumerate() {
                    *v = (0..3).map(|k| a[i][k] * b[k][j]).sum();
                }
            }
            r
        };
        let m = mul(&rx, &mul(&ry, &rz));
        let rot = |v: V3| -> V3 {
            [
                m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
                m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
                m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
            ]
        };
        let (cols, filas) = (rej.cols, rej.filas);
        self.zbuf.fill(0.0);
        self.lum.fill(0.0);
        let luz = self.luz;
        for pt in &self.puntos {
            let c = rot(pt.c);
            let n = rot(pt.n);
            let b = rot(pt.b);
            for &(st, ct) in &self.seccion {
                let nx = ct * n[0] + st * b[0];
                let ny = ct * n[1] + st * b[1];
                let nz = ct * n[2] + st * b[2];
                let z = K2 + c[2] + self.tubo * nz;
                let ooz = 1.0 / z;
                let xp = (self.cx + self.k1 * ooz * (c[0] + self.tubo * nx)) as i32;
                let yp = (self.cy - self.k1 * ooz * (c[1] + self.tubo * ny)) as i32;
                if xp < 0 || yp < 0 || xp >= cols || yp >= filas {
                    continue;
                }
                let i = (yp * cols + xp) as usize;
                if ooz > self.zbuf[i] {
                    self.zbuf[i] = ooz;
                    self.lum[i] = nx * luz[0] + ny * luz[1] + nz * luz[2];
                }
            }
        }
        let n = self.rampa.len();
        for fy in 0..filas {
            for fx in 0..cols {
                let i = (fy * cols + fx) as usize;
                let l = self.lum[i];
                if self.zbuf[i] == 0.0 || l <= 0.0 {
                    rej.set(fx, fy, b' ', 0);
                } else {
                    let f = (l * 0.85).clamp(0.0, 1.0);
                    let idx = ((f * n as f64) as usize).min(n - 1);
                    let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
                    rej.set(fx, fy, self.rampa[idx], nivel);
                }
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

    fn gen_con(cols: i32, filas: i32, extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols,
            filas,
            semilla: 7,
            fps: 10,
        };
        let p: toml::Table = extra.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    fn visibles(r: &Rejilla) -> usize {
        r.celdas.iter().filter(|c| c.1 > 0).count()
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen_con(120, 68, ""), gen_con(120, 68, ""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = visibles(&ra);
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        for i in [0, 119, 119 * 68, 120 * 68 - 1] {
            assert_eq!(ra.celdas[i].1, 0);
        }
    }

    #[test]
    fn cambio_entre_ticks_moderado() {
        let mut g = gen_con(120, 68, "");
        let (mut r0, mut r1) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        g.calcular(30, &mut r0);
        g.calcular(31, &mut r1);
        let cambian = r0
            .celdas
            .iter()
            .zip(&r1.celdas)
            .filter(|(a, b)| a != b)
            .count();
        assert!(cambian > 0 && cambian < visibles(&r0), "cambian: {cambian}");
    }

    #[test]
    fn sin_panico_en_los_limites() {
        for (c, f) in [(1, 1), (400, 225)] {
            for extra in [
                "",
                "radio = 1.0\ntubo = 0.8\nvelocidad = 10.0",
                "radio = 0.02\ntubo = 0.15\nvelocidad = 0.0",
            ] {
                let mut g = gen_con(c, f, extra);
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 1_000_000_000] {
                    g.calcular(j, &mut r);
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con(120, 68, "");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("nudo: {:?} por tick", t0.elapsed() / 300);
    }
}
