//! Modo `reaccion`: reacción-difusión Gray-Scott sobre la rejilla de celdas,
//! mapeada a una rampa de caracteres. Sin reinicios: si V muere o se estanca
//! se añaden gotas nuevas; si cubre demasiado se "come" un círculo pequeño.

use super::super::entero_rango;
use super::{mezcla, num_rango, pasos_a_dar, texto_param, ComunCtx, Generador, Rejilla, Rng};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "f",
    "k",
    "pasos_por_tick",
    "du",
    "dv",
    "rampa",
    "umbral",
    "max_generaciones",
    "manchas",
];

struct Reaccion {
    cols: usize,
    filas: usize,
    f: f32,
    k: f32,
    du: f32,
    dv: f32,
    pasos: u32,
    rampa: Vec<u8>,
    umbral: f32,
    max_gen: u64,
    manchas: usize,
    semilla: u64,
    reinicios: u64,
    /// Ticks desde la última siembra.
    gen: u64,
    u: Vec<f32>,
    v: Vec<f32>,
    u2: Vec<f32>,
    v2: Vec<f32>,
    /// Media de V en la última comprobación de estancamiento.
    media_prev: f32,
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let (cols, filas) = (ctx.cols.max(3) as usize, ctx.filas.max(3) as usize);
    let n = cols * filas;
    let mut r = Reaccion {
        cols,
        filas,
        f: num_rango(p, "f", 0.037, 0.0, 0.1, avisos) as f32,
        k: num_rango(p, "k", 0.06, 0.0, 0.1, avisos) as f32,
        du: num_rango(p, "du", 0.2, 0.01, 0.3, avisos) as f32,
        dv: num_rango(p, "dv", 0.1, 0.005, 0.3, avisos) as f32,
        pasos: entero_rango(p, "pasos_por_tick", 8, 1, 64, avisos) as u32,
        rampa: texto_param(p, "rampa", " .:-=+*#", true, avisos),
        umbral: num_rango(p, "umbral", 0.12, 0.0, 0.39, avisos) as f32,
        max_gen: entero_rango(p, "max_generaciones", 1500, 10, 1_000_000, avisos) as u64,
        manchas: entero_rango(p, "manchas", 0, 0, 500, avisos) as usize,
        semilla: ctx.semilla,
        reinicios: 0,
        gen: 0,
        u: vec![1.0; n],
        v: vec![0.0; n],
        u2: vec![1.0; n],
        v2: vec![0.0; n],
        media_prev: -1.0,
        ultimo: None,
    };
    r.u.fill(1.0);
    r.v.fill(0.0);
    let n0 = r.num_gotas();
    r.gotas(n0);
    Box::new(r)
}

impl Reaccion {
    fn num_gotas(&self) -> usize {
        if self.manchas > 0 {
            self.manchas
        } else {
            (self.cols * self.filas / 600).max(3)
        }
    }

    /// Añade `n` gotas de V en zonas aleatorias (sin tocar el resto).
    fn gotas(&mut self, n: usize) {
        let mut rng = Rng::new(mezcla(
            self.semilla ^ self.reinicios.wrapping_mul(0x5851_F42D),
        ));
        self.reinicios += 1;
        let (cols, filas) = (self.cols as i32, self.filas as i32);
        for _ in 0..n {
            let cx = (rng.sig() % cols as u64) as i32;
            let cy = (rng.sig() % filas as u64) as i32;
            let rad = 1 + (rng.sig() % 3) as i32;
            for dy in -rad..=rad {
                for dx in -rad..=rad {
                    if dx * dx + dy * dy > rad * rad + 1 {
                        continue;
                    }
                    let x = (cx + dx).rem_euclid(cols);
                    let y = (cy + dy).rem_euclid(filas);
                    let i = (y * cols + x) as usize;
                    self.u[i] = 0.5;
                    self.v[i] = 0.25 + 0.05 * rng.f64() as f32;
                }
            }
        }
    }

    /// "Come" un círculo aleatorio (U=1, V=0) para que vuelva a crecer.
    fn comer(&mut self) {
        let mut rng = Rng::new(mezcla(
            self.semilla ^ self.reinicios.wrapping_mul(0x5851_F42D) ^ 0xEA7,
        ));
        self.reinicios += 1;
        let (cols, filas) = (self.cols as i32, self.filas as i32);
        let cx = (rng.sig() % cols as u64) as i32;
        let cy = (rng.sig() % filas as u64) as i32;
        let rad = 5 + (rng.sig() % 3) as i32;
        for dy in -rad..=rad {
            for dx in -rad..=rad {
                if dx * dx + dy * dy <= rad * rad {
                    let x = (cx + dx).rem_euclid(cols);
                    let y = (cy + dy).rem_euclid(filas);
                    let i = (y * cols + x) as usize;
                    self.u[i] = 1.0;
                    self.v[i] = 0.0;
                }
            }
        }
    }

    /// Un paso de Gray-Scott (Laplaciano de 9 puntos, toroidal, dt = 1).
    fn paso(&mut self) {
        let (cols, filas) = (self.cols, self.filas);
        let (f, k, du, dv) = (self.f, self.k, self.du, self.dv);
        for y in 0..filas {
            let ya = ((y + filas - 1) % filas) * cols;
            let yc = y * cols;
            let yb = ((y + 1) % filas) * cols;
            for x in 0..cols {
                let xa = if x == 0 { cols - 1 } else { x - 1 };
                let xb = if x + 1 == cols { 0 } else { x + 1 };
                let i = yc + x;
                let lap = |a: &[f32]| {
                    -a[i]
                        + 0.2 * (a[yc + xa] + a[yc + xb] + a[ya + x] + a[yb + x])
                        + 0.05 * (a[ya + xa] + a[ya + xb] + a[yb + xa] + a[yb + xb])
                };
                let (u, v) = (self.u[i], self.v[i]);
                let uvv = u * v * v;
                self.u2[i] = (u + du * lap(&self.u) - uvv + f * (1.0 - u)).clamp(0.0, 1.0);
                self.v2[i] = (v + dv * lap(&self.v) + uvv - (f + k) * v).clamp(0.0, 1.0);
            }
        }
        std::mem::swap(&mut self.u, &mut self.u2);
        std::mem::swap(&mut self.v, &mut self.v2);
    }
}

impl Generador for Reaccion {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let ticks = pasos_a_dar(self.ultimo, j);
        self.ultimo = Some(j);
        for _ in 0..ticks {
            for _ in 0..self.pasos {
                self.paso();
            }
            self.gen += 1;
            // Cada 60 ticks: limpiar NaN celda a celda y mantener la vida.
            let mut gota = self.gen.is_multiple_of(self.max_gen);
            if self.gen.is_multiple_of(60) {
                for i in 0..self.v.len() {
                    if !self.u[i].is_finite() || !self.v[i].is_finite() {
                        self.u[i] = 1.0;
                        self.v[i] = 0.0;
                    }
                }
                let media = self.v.iter().sum::<f32>() / self.v.len() as f32;
                if media < 0.002 || (media - self.media_prev).abs() < 1e-4 {
                    gota = true;
                }
                self.media_prev = media;
                let cubiertas = self.v.iter().filter(|&&v| v >= self.umbral).count();
                if cubiertas * 100 > self.v.len() * 55 {
                    self.comer();
                }
            }
            if gota {
                self.gotas(1);
            }
        }
        let nr = self.rampa.len();
        let (u0, span) = (self.umbral, (0.4 - self.umbral).max(0.01));
        for y in 0..self.filas {
            for x in 0..self.cols {
                let v = self.v[y * self.cols + x];
                if v < u0 {
                    rej.set(x as i32, y as i32, b' ', 0);
                } else {
                    let t = ((v - u0) / span).clamp(0.0, 0.999);
                    let i = 1 + (t * (nr - 1) as f32) as usize;
                    let nivel = 1 + (t * 6.0) as u8;
                    rej.set(x as i32, y as i32, self.rampa[i.min(nr - 1)], nivel);
                }
            }
        }
    }

    fn anima(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn correr(ticks: i64) -> Rejilla {
        let ctx = ComunCtx {
            cols: 40,
            filas: 24,
            semilla: 9,
            fps: 10,
        };
        let mut g = nuevo(&toml::Table::new(), &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(40, 24);
        for j in 0..ticks {
            g.calcular(j, &mut r);
        }
        r
    }

    #[test]
    fn determinista() {
        assert_eq!(correr(20).celdas, correr(20).celdas);
    }

    #[test]
    fn hay_celdas_visibles() {
        assert!(correr(5).celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn sin_saltos_bruscos() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 5,
            fps: 10,
        };
        let mut g = nuevo(&toml::Table::new(), &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(120, 68);
        let mut ant: Vec<_> = Vec::new();
        let mut vacio = 0;
        for j in 0..5000 {
            g.calcular(j, &mut r);
            if j > 0 {
                let dif = r.celdas.iter().zip(&ant).filter(|(a, b)| a != b).count();
                assert!(dif * 4 <= r.celdas.len(), "salto en tick {j}: {dif}");
            }
            if r.celdas.iter().all(|c| c.1 == 0) {
                vacio += 1;
                assert!(vacio < 30, "pantalla vacía");
            } else {
                vacio = 0;
            }
            ant.clone_from(&r.celdas);
        }
    }

    #[test]
    fn valores_acotados() {
        let ctx = ComunCtx {
            cols: 30,
            filas: 20,
            semilla: 2,
            fps: 10,
        };
        let mut r = Reaccion {
            cols: 30,
            filas: 20,
            f: 0.037,
            k: 0.06,
            du: 0.2,
            dv: 0.1,
            pasos: 1,
            rampa: b" .:".to_vec(),
            umbral: 0.1,
            max_gen: 100,
            manchas: 0,
            semilla: ctx.semilla,
            reinicios: 0,
            gen: 0,
            u: vec![1.0; 600],
            v: vec![0.0; 600],
            u2: vec![1.0; 600],
            v2: vec![0.0; 600],
            media_prev: -1.0,
            ultimo: None,
        };
        r.gotas(3);
        for _ in 0..200 {
            r.paso();
        }
        assert!(r.v.iter().all(|x| (0.0..=1.0).contains(x) && x.is_finite()));
    }
}
