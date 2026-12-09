//! Modo `toro`: donut 3D que gira despacio en dos ejes, con z-buffer por
//! celda y luminancia → rampa. Las celdas son cuadradas: sin corrección de
//! aspecto. Función pura del tiempo: sin estado.

use super::{num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["radio", "centro", "velocidad", "rampa"];

const RAMPA_TORO: &str = ".,-~:;=!*#$@";
/// Radio del tubo (R1) y del anillo (R2), y distancia de la cámara.
const R1: f64 = 1.0;
const R2: f64 = 2.0;
const K2: f64 = 8.0;

struct Toro {
    fps: u32,
    vel: f64,
    rampa: Vec<u8>,
    cx: f64,
    cy: f64,
    k1: f64,
    /// Senos y cosenos precalculados del tubo (theta) y del anillo (phi).
    theta: Vec<(f64, f64)>,
    phi: Vec<(f64, f64)>,
    zbuf: Vec<f64>,
    lum: Vec<f64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let radio = num_rango(p, "radio", 0.35, 0.02, 1.0, avisos);
    let (fx, fy) = match p.get("centro").and_then(|v| v.as_array()) {
        Some(a) if a.len() == 2 => {
            let n = |v: &toml::Value| v.as_float().or(v.as_integer().map(|i| i as f64));
            match (n(&a[0]), n(&a[1])) {
                (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => {
                    (x, y)
                }
                _ => {
                    avisos.push("centro: se esperaba [x, y] en 0..1, se usa [0.5, 0.5]".into());
                    (0.5, 0.5)
                }
            }
        }
        Some(_) => {
            avisos.push("centro: se esperaba [x, y] en 0..1, se usa [0.5, 0.5]".into());
            (0.5, 0.5)
        }
        None => {
            if p.contains_key("centro") {
                avisos.push("centro: se esperaba [x, y] en 0..1, se usa [0.5, 0.5]".into());
            }
            (0.5, 0.5)
        }
    };
    // Radio exterior en celdas: radio × alto.
    let r_celdas = radio * ctx.filas as f64;
    let k1 = r_celdas * K2 / (R1 + R2);
    // Muestreo lo bastante fino para no dejar huecos (≈0.4 celda por paso).
    let pasos = |r: f64| ((TAU * r * k1 / K2 / 0.4).ceil() as usize).clamp(24, 1200);
    let tabla = |n: usize| -> Vec<(f64, f64)> {
        (0..n)
            .map(|i| (TAU * i as f64 / n as f64).sin_cos())
            .collect()
    };
    let n = (ctx.cols * ctx.filas) as usize;
    Box::new(Toro {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.35, 0.0, 10.0, avisos),
        rampa: texto_param(p, "rampa", RAMPA_TORO, true, avisos),
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        k1,
        theta: tabla(pasos(R1)),
        phi: tabla(pasos(R1 + R2)),
        zbuf: vec![0.0; n],
        lum: vec![0.0; n],
    })
}

impl Generador for Toro {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let (sa, ca) = (t * self.vel).sin_cos();
        let (sb, cb) = (t * self.vel * 0.55 + 0.7).sin_cos();
        let (cols, filas) = (rej.cols, rej.filas);
        self.zbuf.fill(0.0);
        self.lum.fill(0.0);
        for &(st, ct) in &self.theta {
            let circx = R2 + R1 * ct;
            let circy = R1 * st;
            for &(sp, cp) in &self.phi {
                let x = circx * (cb * cp + sa * sb * sp) - circy * ca * sb;
                let y = circx * (sb * cp - sa * cb * sp) + circy * ca * cb;
                let z = K2 + ca * circx * sp + circy * sa;
                let ooz = 1.0 / z;
                let xp = (self.cx + self.k1 * ooz * x) as i32;
                let yp = (self.cy - self.k1 * ooz * y) as i32;
                if xp < 0 || yp < 0 || xp >= cols || yp >= filas {
                    continue;
                }
                let i = (yp * cols + xp) as usize;
                if ooz > self.zbuf[i] {
                    self.zbuf[i] = ooz;
                    self.lum[i] =
                        cp * ct * sb - ca * ct * sp - sa * st + cb * (ca * st - ct * sa * sp);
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
                    // Luminancia máxima ≈ √2.
                    let f = (l / std::f64::consts::SQRT_2).clamp(0.0, 1.0);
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
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 10,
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
        // Las esquinas quedan vacías.
        assert_eq!(ra.celdas[0].1, 0);
    }
}
