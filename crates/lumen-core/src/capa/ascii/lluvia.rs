//! Modo `lluvia`: columnas de caracteres que caen con estela.

use super::{
    entero_rango, hash, num_rango, rango2, texto_param, unitario, ComunCtx, Generador, Rejilla,
    Rng, NIVELES,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "densidad", "estela", "cambio", "caracteres"];

const CARACTERES: &str = "0123456789ABCDEF<>/\\|=+*#:.";

/// Parámetros deterministas de una columna de lluvia.
struct Gota {
    /// Velocidad de caída (celdas/s).
    v: f64,
    /// Periodo del ciclo (s) y duración de una gota completa (s).
    periodo: f64,
    dur: f64,
    fase: f64,
    semilla: u64,
}

struct Lluvia {
    fps: u32,
    cols_gota: Vec<Gota>,
    estela: i32,
    cambio: f64,
    caracteres: Vec<u8>,
    semilla: u64,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let densidad = num_rango(p, "densidad", 0.25, 0.0, 1.0, avisos);
    let vel = rango2(p, "velocidad", (3.0, 9.0), 0.1, 200.0, avisos);
    let estela = entero_rango(p, "estela", 14, 2, 60, avisos) as i32;
    let cambio = num_rango(p, "cambio", 0.6, 0.05, 60.0, avisos);
    let caracteres = texto_param(p, "caracteres", CARACTERES, false, avisos);
    let semilla = ctx.semilla;
    let mut rng = Rng::new(semilla ^ 0x1AB);
    let cols_gota = (0..ctx.cols)
        .map(|c| {
            let v = rng.entre(vel.0, vel.1);
            let dur = (ctx.filas + estela) as f64 / v;
            // Con densidad d la gota ocupa una fracción d del ciclo.
            let periodo = if densidad > 0.0 {
                dur / densidad
            } else {
                f64::MAX
            };
            Gota {
                v,
                periodo,
                dur,
                fase: rng.f64(),
                semilla: hash(semilla, c as i64, 7, 0),
            }
        })
        .collect();
    Box::new(Lluvia {
        fps: ctx.fps,
        cols_gota,
        estela,
        cambio,
        caracteres,
        semilla,
    })
}

impl Generador for Lluvia {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let filas = rej.filas;
        rej.limpiar();
        for (fx, g) in self.cols_gota.iter().enumerate() {
            if g.periodo == f64::MAX {
                continue;
            }
            let tau = t + g.fase * g.periodo;
            let k = (tau / g.periodo).floor();
            let u = tau - k * g.periodo;
            // Instante de salida dentro del ciclo (determinista por ciclo).
            let libre = (g.periodo - g.dur).max(0.0);
            let u = u - unitario(hash(g.semilla, k as i64, 1, 0)) * libre;
            if u < 0.0 || u >= g.dur {
                continue;
            }
            let cabeza = (u * g.v).floor() as i32;
            for d in 0..self.estela {
                let fy = cabeza - d;
                if fy < 0 || fy >= filas {
                    continue;
                }
                let nivel = if d == 0 {
                    NIVELES
                } else {
                    ((NIVELES as f64) * (1.0 - d as f64 / self.estela as f64)).ceil() as u8
                };
                // Cada celda cambia de carácter a su propio ritmo.
                let h0 = hash(self.semilla, fx as i64, fy as i64, 3);
                let paso = (t / self.cambio + unitario(h0)).floor() as i64;
                let h = hash(self.semilla, fx as i64, fy as i64, paso + 11);
                let ch = self.caracteres[(h % self.caracteres.len() as u64) as usize];
                rej.set(fx as i32, fy, ch, nivel.clamp(1, NIVELES));
            }
        }
    }

    fn anima(&self) -> bool {
        self.cols_gota.iter().any(|g| g.periodo != f64::MAX)
    }
}
