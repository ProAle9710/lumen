//! Modo `lava`: lámpara de lava. Unas pocas gotas (metaballs) redondas suben y
//! bajan despacio por una columna invisible (ancho útil ≤ el de la pantalla); a veces se tocan, se funden con un
//! cuello suave y se separan. Cada gota se sombrea como una esfera (altura
//! h = √(1-(1-u)²) del campo normalizado) con luz arriba a la izquierda y la
//! luminancia continua se mapea a la rampa. Función pura del tick.

use super::{
    entero_rango, hash, num_rango, texto_param, unitario, ComunCtx, Generador, Rejilla, NIVELES,
};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["gotas", "velocidad", "tamano", "rampa"];

const RAMPA_LAVA: &str = ".,-~:;=!*#$@";
/// Umbral del campo: la superficie está donde la suma llega a este valor.
const UMBRAL: f64 = 0.5;
/// Radio de influencia / radio visible de una gota aislada: (1 - U^(1/3))^-0.5.
const INFLUENCIA: f64 = 2.2;

struct Gota {
    /// Radio de influencia en celdas.
    rf: f64,
    ph: [f64; 3],
    m: f64,
    /// Carril horizontal (-1..1) dentro de la columna.
    carril: f64,
}

struct Lava {
    fps: u32,
    vel: f64,
    rampa: Vec<u8>,
    gotas: Vec<Gota>,
    cx: f64,
    ancho: f64,
    alto: f64,
    /// Radio visible medio (celdas): escala la altura de la esfera.
    r: f64,
    luz: [f64; 3],
    medio: [f64; 3],
}

fn norm(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let n = entero_rango(p, "gotas", 6, 1, 12, avisos) as usize;
    let tamano = num_rango(p, "tamano", 0.12, 0.03, 0.2, avisos);
    let vel = num_rango(p, "velocidad", 0.15, 0.0, 5.0, avisos);
    let rampa = texto_param(p, "rampa", RAMPA_LAVA, true, avisos);
    let alto = ctx.filas as f64;
    let cols = ctx.cols as f64;
    let r = tamano * alto * 0.85;
    let gotas = (0..n)
        .map(|i| {
            let u = |k: i64| unitario(hash(ctx.semilla, i as i64, k, 0x1A7A));
            Gota {
                rf: r * INFLUENCIA * (0.8 + 0.4 * u(0)),
                ph: [u(1) * TAU, u(2) * TAU, u(3) * TAU],
                m: 0.8 + 0.6 * u(4),
                // Reparto casi uniforme de carriles (razón áurea) con algo de azar.
                carril: ((i as f64 * 0.618 + 0.1 * u(5)) % 1.0) * 2.0 - 1.0,
            }
        })
        .collect();
    let luz = norm([-0.5, -0.55, 0.7]);
    let medio = norm([luz[0], luz[1], luz[2] + 1.0]);
    Box::new(Lava {
        fps: ctx.fps,
        vel,
        rampa,
        gotas,
        cx: cols / 2.0,
        ancho: 0.5 * alto.min(cols),
        alto,
        r,
        luz,
        medio,
    })
}

impl Generador for Lava {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64 * self.vel;
        // Posición de cada gota: (x, y, 1/rf²). Siempre dentro de la pantalla.
        let pos: Vec<(f64, f64, f64)> = self
            .gotas
            .iter()
            .map(|g| {
                let a = t * g.m * 1.3;
                let y = 0.5 + 0.31 * (0.8 * (a + g.ph[0]).sin() + 0.2 * (2.1 * a + g.ph[1]).sin());
                let x = self.cx + self.ancho * (0.8 * g.carril + 0.25 * (a * 0.7 + g.ph[2]).sin());
                (x, y * self.alto, 1.0 / (g.rf * g.rf))
            })
            .collect();
        let n = self.rampa.len();
        let (cols, filas) = (rej.cols, rej.filas);
        for fy in 0..filas {
            let py = fy as f64 + 0.5;
            for fx in 0..cols {
                let px = fx as f64 + 0.5;
                let (mut s, mut gx, mut gy) = (0.0, 0.0, 0.0);
                for &(x, y, ir2) in &pos {
                    let (dx, dy) = (px - x, py - y);
                    let q = (dx * dx + dy * dy) * ir2;
                    if q < 1.0 {
                        let u = 1.0 - q;
                        s += u * u * u;
                        let d = -6.0 * u * u * ir2;
                        gx += d * dx;
                        gy += d * dy;
                    }
                }
                if s < UMBRAL {
                    rej.set(fx, fy, b' ', 0);
                    continue;
                }
                // Altura h = R·√(campo - base): cúpula con relieve también en la
                // masa fundida; su pendiente es R·∇campo / (2·√(campo - base)).
                let c = self.r / (2.0 * (s - 0.4 * UMBRAL).sqrt());
                let nn = norm([-gx * c, -gy * c, 1.0]);
                let l = self.luz;
                let dif = (nn[0] * l[0] + nn[1] * l[1] + nn[2] * l[2]).max(0.0);
                let m = self.medio;
                let esp = (nn[0] * m[0] + nn[1] * m[1] + nn[2] * m[2])
                    .max(0.0)
                    .powi(30);
                let f = (0.9 * dif + 0.25 * esp).clamp(0.0, 1.0);
                if f < 0.05 {
                    rej.set(fx, fy, b' ', 0);
                    continue;
                }
                let idx = ((f * n as f64) as usize).min(n - 1);
                let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
                rej.set(fx, fy, self.rampa[idx], nivel);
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

    fn gen() -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        nuevo(&toml::Table::new(), &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen(), gen());
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        assert_eq!(ra.celdas[0].1, 0);
    }

    #[test]
    fn sin_saltos_entre_ticks() {
        let mut g = gen();
        let (mut a, mut b) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in (0..600).step_by(37) {
            g.calcular(j, &mut a);
            g.calcular(j + 1, &mut b);
            let cambian = a
                .celdas
                .iter()
                .zip(&b.celdas)
                .filter(|(x, y)| x != y)
                .count();
            assert!(cambian < a.celdas.len() / 10, "j={j}: cambian {cambian}");
        }
    }

    #[test]
    fn sin_panico_en_limites() {
        for (c, f) in [(1, 1), (400, 225), (7, 300)] {
            let ctx = ComunCtx {
                cols: c,
                filas: f,
                semilla: 1,
                fps: 60,
            };
            for src in ["", "gotas = 12\nvelocidad = 5.0\ntamano = 0.2"] {
                let p: toml::Table = src.parse().unwrap();
                let mut g = nuevo(&p, &ctx, &mut Vec::new());
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 1_000_000_000] {
                    g.calcular(j, &mut r);
                }
            }
        }
    }
}
