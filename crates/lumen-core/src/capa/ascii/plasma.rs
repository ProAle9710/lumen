//! Modo `plasma`: plasma clásico (suma de senos en x, y, diagonal y radial
//! con fases que avanzan con el tiempo) mapeado a la rampa de caracteres.
//! Función pura del tiempo: sin estado.

use super::{num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES, RAMPA};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "escala_plasma", "umbral", "rampa"];

struct Plasma {
    fps: u32,
    /// Ciclos de fase por segundo.
    vel: f64,
    /// Celdas por radián de onda.
    escala: f64,
    umbral: f64,
    rampa: Vec<u8>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    Box::new(Plasma {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.15, 0.0, 10.0, avisos),
        escala: num_rango(p, "escala_plasma", 18.0, 1.0, 500.0, avisos) / std::f64::consts::TAU,
        umbral: num_rango(p, "umbral", 0.45, 0.0, 1.0, avisos),
        rampa: texto_param(p, "rampa", RAMPA, true, avisos),
    })
}

impl Generador for Plasma {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let ph = t * self.vel * std::f64::consts::TAU;
        let (cols, filas) = (rej.cols, rej.filas);
        let n = self.rampa.len();
        // Centro de la onda radial: orbita despacio.
        let rx = cols as f64 * (0.5 + 0.25 * (ph * 0.37).sin());
        let ry = filas as f64 * (0.5 + 0.25 * (ph * 0.29 + 1.0).cos());
        let k = 1.0 / self.escala;
        // Ondas que solo dependen de la columna o de la diagonal: una vez por tick.
        let onda_x: Vec<f64> = (0..cols).map(|x| (x as f64 * k + ph).sin()).collect();
        let onda_xy: Vec<f64> = (0..cols + filas)
            .map(|s| (s as f64 * k * 0.7 + ph * 1.3).sin())
            .collect();
        for fy in 0..filas {
            let b = (fy as f64 * k * 1.3 - ph * 0.8).sin();
            for fx in 0..cols {
                let (x, y) = (fx as f64, fy as f64);
                let (a, c) = (onda_x[fx as usize], onda_xy[(fx + fy) as usize]);
                let d = (((x - rx).powi(2) + (y - ry).powi(2)).sqrt() * k * 1.1 - ph * 1.1).sin();
                let v = ((a + b + c + d) * 0.125 + 0.5).clamp(0.0, 1.0);
                if v < self.umbral {
                    rej.set(fx, fy, b' ', 0);
                } else {
                    let f = ((v - self.umbral) / (1.0 - self.umbral).max(1e-9)).clamp(0.0, 1.0);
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
        for j in [0, 1, 2, 50] {
            a.calcular(j, &mut ra);
        }
        b.calcular(50, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 0 && vis < ra.celdas.len(), "visibles: {vis}");
    }
}
