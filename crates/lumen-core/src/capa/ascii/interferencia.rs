//! Modo `interferencia`: ondas circulares desde 2-4 fuentes que se mueven
//! despacio (Lissajous); solo se dibujan las crestas → anillos con moiré.
//! Función pura del tiempo: sin estado.

use super::{num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES, RAMPA};
use crate::capa::entero_rango;
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["fuentes", "longitud_onda", "velocidad", "umbral", "rampa"];

struct Fuente {
    fx: f64,
    fy: f64,
    px: f64,
    py: f64,
    ax: f64,
    ay: f64,
}

struct Interferencia {
    fps: u32,
    vel: f64,
    longitud: f64,
    umbral: f64,
    rampa: Vec<u8>,
    fuentes: Vec<Fuente>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let n = entero_rango(p, "fuentes", 3, 2, 4, avisos) as usize;
    let fuentes = (0..n)
        .map(|i| {
            let u = |k: i64| super::unitario(super::hash(ctx.semilla, i as i64, k, 0x1F));
            Fuente {
                // Frecuencias lentas y distintas entre sí (ciclos por unidad de fase).
                fx: 0.6 + 0.8 * u(0),
                fy: 0.5 + 0.9 * u(1),
                px: TAU * u(2),
                py: TAU * u(3),
                ax: 0.22 + 0.2 * u(4),
                ay: 0.22 + 0.2 * u(5),
            }
        })
        .collect();
    Box::new(Interferencia {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.25, 0.0, 10.0, avisos),
        longitud: num_rango(p, "longitud_onda", 14.0, 1.0, 200.0, avisos),
        umbral: num_rango(p, "umbral", 0.92, 0.0, 0.99, avisos),
        rampa: texto_param(p, "rampa", RAMPA, true, avisos),
        fuentes,
    })
}

impl Generador for Interferencia {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let (cols, filas) = (rej.cols as f64, rej.filas as f64);
        // Las fuentes se mueven mucho más despacio que las ondas.
        let mov = t * self.vel * 0.12 * TAU;
        let pos: Vec<(f64, f64)> = self
            .fuentes
            .iter()
            .map(|s| {
                (
                    cols * (0.5 + s.ax * (mov * s.fx + s.px).sin()),
                    filas * (0.5 + s.ay * 1.4 * (mov * s.fy + s.py).sin()),
                )
            })
            .collect();
        let fase = t * self.vel * TAU;
        let k = TAU / self.longitud;
        let n = self.rampa.len();
        for fy in 0..rej.filas {
            for fx in 0..rej.cols {
                let (x, y) = (fx as f64, fy as f64);
                // Cada fuente aporta su cresta (anillo); donde se cruzan suman.
                let v: f64 = pos
                    .iter()
                    .map(|&(sx, sy)| {
                        let c = ((x - sx).hypot(y - sy) * k - fase).cos();
                        (c - self.umbral).max(0.0)
                    })
                    .sum::<f64>()
                    / (1.0 - self.umbral).max(1e-9);
                let v = v.min(1.0);
                if v <= 0.0 {
                    rej.set(fx, fy, b' ', 0);
                } else {
                    let idx = ((v * n as f64) as usize).min(n - 1);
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

    fn gen() -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 60,
            filas: 34,
            semilla: 7,
            fps: 10,
        };
        nuevo(&toml::Table::new(), &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_y_visible() {
        let (mut a, mut b) = (gen(), gen());
        let (mut ra, mut rb) = (Rejilla::nueva(60, 34), Rejilla::nueva(60, 34));
        for j in [0, 3, 40] {
            a.calcular(j, &mut ra);
        }
        b.calcular(40, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 0 && vis < ra.celdas.len() / 2, "visibles: {vis}");
    }
}
