//! Modo `campo`: nubes de ruido fractal que se desplazan, mapeadas a una rampa.

use super::{fractal, num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES, RAMPA};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "escala_ruido", "umbral", "rampa"];

struct Campo {
    fps: u32,
    /// Desplazamiento del ruido en unidades de ruido por segundo.
    vel: f64,
    /// Celdas por periodo del ruido.
    escala_ruido: f64,
    umbral: f64,
    rampa: Vec<u8>,
    sem_a: u64,
    sem_b: u64,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let velocidad = num_rango(p, "velocidad", 0.03, 0.0, 10.0, avisos);
    let escala_ruido = num_rango(p, "escala_ruido", 12.0, 1.0, 500.0, avisos);
    let umbral = num_rango(p, "umbral", 0.35, 0.0, 1.0, avisos);
    let rampa = texto_param(p, "rampa", RAMPA, true, avisos);
    Box::new(Campo {
        fps: ctx.fps,
        // La velocidad es fracción de pantalla (ancho) por segundo.
        vel: velocidad * ctx.cols as f64 / escala_ruido,
        escala_ruido,
        umbral,
        rampa,
        sem_a: ctx.semilla ^ 0xAAAA,
        sem_b: ctx.semilla ^ 0xBBBB,
    })
}

impl Generador for Campo {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let (cols, filas) = (rej.cols, rej.filas);
        // Dos capas de ruido que se desplazan en direcciones distintas:
        // las nubes cambian de forma, no solo se trasladan.
        let vel = self.vel;
        let (ax, ay) = (vel * 0.97, vel * 0.24);
        let (bx, by) = (-vel * 0.35, vel * 0.60);
        let n = self.rampa.len();
        for fy in 0..filas {
            for fx in 0..cols {
                let x = fx as f64 / self.escala_ruido;
                let y = fy as f64 / self.escala_ruido;
                let a = fractal(self.sem_a, x + ax * t, y + ay * t);
                let b = fractal(self.sem_b, x + bx * t + 31.7, y + by * t + 5.3);
                // El promedio comprime el rango: se estira alrededor de 0.5.
                let v = (((a + b) * 0.5 - 0.5) * 2.4 + 0.5).clamp(0.0, 1.0);
                if v < self.umbral {
                    rej.set(fx, fy, b' ', 0);
                } else {
                    let f = ((v - self.umbral) / (1.0 - self.umbral).max(1e-9)).clamp(0.0, 1.0);
                    let idx = ((f * n as f64) as usize).min(n - 1);
                    // El nivel sigue al índice: no añade umbrales de cambio.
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
