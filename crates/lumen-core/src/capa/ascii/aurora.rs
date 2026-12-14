//! Modo `aurora`: aurora boreal sobre una cordillera. Cortinas verticales
//! cuya curva base es ruido 1D que se desplaza despacio; el brillo es alto en
//! el borde inferior y decae hacia arriba, con estrías verticales finas que
//! se mueven. Debajo, dos capas de montañas (fija, calculada una vez) y un
//! lago opcional con el reflejo invertido y atenuado. Función pura del tick.

use super::{
    bool_param, entero_rango, hash, num_rango, ruido, suave, unitario, Celda, ComunCtx, Generador,
    Rejilla, VACIA,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "bandas", "montanas", "reflejo", "estrellas"];

struct Aurora {
    fps: u32,
    vel: f64,
    bandas: usize,
    reflejo: bool,
    estrellas: bool,
    semilla: u64,
    /// Montañas y orilla del lago ya dibujadas (estáticas).
    fijo: Vec<Celda>,
    /// Primera fila ocupada por montaña en cada columna (el cielo es lo de arriba).
    cielo: Vec<i32>,
    /// Fila de la orilla del lago (reflejo hacia abajo).
    orilla: i32,
    /// Intensidad de la aurora del tick (reutilizada).
    aur: Vec<f32>,
}

/// Relieve en [0, 1] con picos afilados (ruido "ridged" de tres octavas).
fn cresta(sem: u64, x: f64) -> f64 {
    let r = |s: u64, f: f64| 1.0 - (2.0 * ruido(sem ^ s, x * f, 0.5) - 1.0).abs();
    0.55 * r(1, 0.06) + 0.3 * r(2, 0.15) + 0.15 * r(3, 0.4)
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let bandas = entero_rango(p, "bandas", 3, 1, 4, avisos) as usize;
    let montanas = num_rango(p, "montanas", 0.7, 0.45, 0.78, avisos);
    let reflejo = bool_param(p, "reflejo", false, avisos);
    let estrellas = bool_param(p, "estrellas", true, avisos);
    let (cols, filas) = (ctx.cols, ctx.filas);
    let (cf, ff) = (cols as f64, filas as f64);
    let sem = ctx.semilla;

    // Crestas (en filas, con decimales): lejana más alta y suave, cercana más baja.
    let n = cols as usize;
    let mm = montanas;
    let lejana: Vec<f64> = (0..n)
        .map(|x| {
            let u = x as f64 / cf.max(1.0) * 120.0;
            (mm - 0.2) * ff - (cresta(sem ^ 0x31, u * 0.5 + 11.0) - 0.55) * 0.3 * ff
        })
        .collect();
    let cercana: Vec<f64> = (0..n)
        .map(|x| {
            let u = x as f64 / cf.max(1.0) * 120.0;
            mm * ff - (cresta(sem ^ 0x32, u * 0.35 + 4.0) - 0.55) * 0.42 * ff
        })
        .collect();
    // Pendiente máxima de 1 fila por columna y filas enteras: un perfil de
    // exactamente una celda por columna.
    let limitar = |v: &[f64]| -> Vec<i32> {
        let mut y = v.to_vec();
        for i in 1..y.len() {
            y[i] = y[i].clamp(y[i - 1] - 1.0, y[i - 1] + 1.0);
        }
        for i in (0..y.len().saturating_sub(1)).rev() {
            y[i] = y[i].clamp(y[i + 1] - 1.0, y[i + 1] + 1.0);
        }
        y.iter().map(|v| v.round() as i32).collect()
    };
    let (lej, cer) = (limitar(&lejana), limitar(&cercana));
    let max_cerc = cer.iter().copied().max().unwrap_or(0) as f64;
    let orilla = ((max_cerc + 3.0).round() as i32)
        .min((0.86 * ff) as i32)
        .min(filas - 2)
        .max(1);

    let mut fj = Rejilla::nueva(cols, filas);
    let mut cielo = vec![filas; n];
    // Carácter del perfil según la diferencia con la columna siguiente.
    let perfil = |v: &[i32], x: usize| -> u8 {
        let y = v[x];
        let (a, b) = (v[x.saturating_sub(1)], v[(x + 1).min(v.len() - 1)]);
        if y < a && y < b {
            b'^'
        } else if b < y {
            b'/'
        } else if b > y {
            b'\\'
        } else {
            b'_'
        }
    };
    for fx in 0..n {
        // Capa lejana: relleno muy tenue y cresta ligera.
        let fl = lej[fx];
        fj.set(fx as i32, fl, perfil(&lej, fx), 1);
        for fy in fl + 1..filas {
            if unitario(hash(sem ^ 0x33, fx as i64, fy as i64, 0)) < 0.16 {
                fj.set(fx as i32, fy, b'.', 1);
            }
        }
        // Capa cercana: solo el perfil; debajo, negro hasta la orilla (tapa lo de detrás).
        let fc = cer[fx];
        fj.set(fx as i32, fc, perfil(&cer, fx), 5);
        for fy in fc + 1..orilla.max(fc + 1) {
            fj.set(fx as i32, fy, b' ', 0);
        }
        cielo[fx] = fl.min(fc).clamp(0, filas);
    }
    // Lago: cuerpo oscuro con unas pocas líneas horizontales muy tenues.
    for fy in orilla..filas {
        for fx in 0..n {
            fj.set(fx as i32, fy, b' ', 0);
        }
        if (fy - orilla) % 3 == 0 {
            for fx in 0..cols {
                if unitario(hash(sem ^ 0x34, fx as i64, fy as i64, 0)) < 0.22 {
                    fj.set(fx, fy, b'-', 1);
                }
            }
        }
    }
    let fijo = fj.celdas;
    Box::new(Aurora {
        fps: ctx.fps,
        vel,
        bandas,
        reflejo,
        estrellas,
        semilla: sem,
        fijo,
        cielo,
        orilla,
        aur: vec![0.0; n * filas as usize],
    })
}

impl Aurora {
    /// Carácter y nivel de una intensidad de aurora (0..1).
    fn pintar_i(i: f32) -> (u8, u8) {
        let ch = if i > 0.7 {
            b'|'
        } else if i > 0.5 {
            b'!'
        } else if i > 0.32 {
            b':'
        } else if i > 0.18 {
            b'\''
        } else {
            b'.'
        };
        (ch, 1 + (i.min(1.0) * 7.0).round() as u8)
    }
}

impl Generador for Aurora {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let tr = j as f64 / self.fps as f64;
        let t = tr * self.vel;
        let (cols, filas) = (rej.cols, rej.filas);
        let (cf, ff) = (cols as f64, filas as f64);
        let nc = cols as usize;
        rej.limpiar();
        self.aur.fill(0.0);

        // Estrellas fijas; algunas titilan de forma continua.
        if self.estrellas {
            let tl = t * 0.6;
            let (paso, fr) = (tl.floor() as i64, suave(tl - tl.floor()));
            for fx in 0..cols {
                for fy in 0..(self.cielo[fx as usize] - 1).min(filas) {
                    let rr = unitario(hash(self.semilla ^ 0x57, fx as i64, fy as i64, 0));
                    if rr >= 0.014 {
                        continue;
                    }
                    if rr < 0.005 {
                        let h =
                            |k: i64| unitario(hash(self.semilla, fx as i64, fy as i64, paso + k));
                        let g = h(0) + (h(1) - h(0)) * fr;
                        // Nunca se apaga: nivel 1 como mínimo, titila hasta 3.
                        let nivel = 1 + (g * 2.99) as u8;
                        rej.set(fx, fy, b'.', nivel);
                    } else {
                        rej.set(fx, fy, if rr < 0.009 { b'.' } else { b'\'' }, 1);
                    }
                }
            }
        }

        // Cortinas: cada banda es una cinta ondulada. Su borde inferior es una
        // curva suave (senos largos + ruido lento) en diagonal suave; de él
        // salen rayos hacia arriba cuya longitud varía suavemente con x.
        for k in 0..self.bandas {
            let kf = k as f64;
            let dir = if k % 2 == 0 { 1.0 } else { -1.0 };
            let semk = self.semilla ^ (0xA0 + k as u64);
            let centro = ff * (0.32 + 0.07 * kf);
            let largo = ff * (0.26 - 0.015 * kf);
            let pend = ff * 0.26 * if k % 2 == 0 { 1.0 } else { -0.7 };
            let (f1, f2) = (3.0 + 0.7 * kf, 7.0 + 1.1 * kf);
            for fx in 0..nc {
                let u = fx as f64 / cf.max(1.0);
                let yb = centro
                    + pend * (u - 0.5)
                    + 0.07 * ff * (u * f1 + t * 0.05 * dir + kf).sin()
                    + 0.025 * ff * (u * f2 - t * 0.08 * dir + 2.0 * kf).sin()
                    + (ruido(semk, u * 6.0 + t * 0.04 * dir, 1.0 + kf) - 0.5) * 0.08 * ff;
                let env = 0.35 + 0.65 * ruido(semk ^ 0x99, u * 4.0 - t * 0.03 * dir, 3.3 * kf);
                let lon = largo * (0.55 + 0.9 * ruido(semk ^ 0x55, u * 7.0 + t * 0.03, 9.0));
                let tope = (self.cielo[fx] - 1).min(filas - 1);
                let y0 = ((yb - lon).floor() as i32).max(0);
                let y1 = ((yb + 3.0).ceil() as i32).min(tope);
                // Estrías finas: modulación por x que deriva despacio.
                let est = 0.4 + 0.6 * ruido(semk ^ 0x77, u * cf * 0.5 + t * 0.10 * dir, kf);
                for fy in y0..=y1 {
                    let d = fy as f64 + 0.5 - yb;
                    let iy = if d <= 0.0 {
                        let h = -d / lon;
                        (-h * 3.0).exp() * (1.0 - h).clamp(0.0, 1.0).powi(2).sqrt()
                    } else {
                        (-d * 1.6).exp()
                    };
                    let ik = (iy * env * est * 1.15) as f32;
                    if ik < 0.04 {
                        continue;
                    }
                    let a = &mut self.aur[fy as usize * nc + fx];
                    *a = 1.0 - (1.0 - *a) * (1.0 - ik);
                }
            }
        }
        for fy in 0..filas {
            for fx in 0..nc {
                let i = self.aur[fy as usize * nc + fx];
                if i >= 0.1 && fy < self.cielo[fx] {
                    let (ch, niv) = Aurora::pintar_i(i);
                    rej.set(fx as i32, fy, ch, niv);
                }
            }
        }

        // Montañas y lago (estáticos) sobre el cielo.
        for (d, &c) in rej.celdas.iter_mut().zip(&self.fijo) {
            if c != VACIA {
                *d = c;
            }
        }
        // Lo que queda bajo la cresta cercana es negro: se vacía lo que no sea fijo.
        // Reflejo invertido, atenuado y con un leve rizado.
        if self.reflejo {
            let k = ((self.orilla as f64 - 0.2 * ff) / (filas - 1 - self.orilla).max(1) as f64)
                .max(1.0);
            for fy in self.orilla + 1..filas {
                let ym = self.orilla - (((fy - self.orilla) as f64) * k) as i32;
                if ym < 0 {
                    break;
                }
                for fx in 0..nc {
                    let rizo = (1.4
                        * (fy as f64 * 0.7 - tr * 0.5 * self.vel + fx as f64 * 0.05).sin())
                    .round() as i32;
                    let xo = (fx as i32 + rizo).clamp(0, cols - 1) as usize;
                    if ym >= self.cielo[xo] {
                        continue;
                    }
                    let mod_ = 0.75 + 0.25 * (fy as f64 * 1.3 + fx as f64 * 0.11 - t * 0.6).sin();
                    let i = self.aur[ym as usize * nc + xo]
                        * 0.5
                        * mod_ as f32
                        * (1.0
                            - (fy - self.orilla) as f32 / (filas - self.orilla).max(1) as f32
                                * 0.5);
                    if i >= 0.07 {
                        let (ch, niv) = Aurora::pintar_i(i);
                        let ch = if ch == b'|' || ch == b'!' { b':' } else { ch };
                        rej.set(fx as i32, fy, ch, niv);
                    }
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
            assert!(cambian < a.celdas.len() / 4, "j={j}: cambian {cambian}");
        }
    }

    #[test]
    fn sin_panico_en_limites() {
        for (c, f) in [(1, 1), (400, 225), (7, 300), (300, 5)] {
            let ctx = ComunCtx {
                cols: c,
                filas: f,
                semilla: 1,
                fps: 60,
            };
            for src in [
                "",
                "velocidad = 10.0\nbandas = 4\nmontanas = 0.78\nreflejo = false\nestrellas = false",
                "velocidad = 0.0\nbandas = 1\nmontanas = 0.45",
            ] {
                let p: toml::Table = src.parse().unwrap();
                let mut g = nuevo(&p, &ctx, &mut Vec::new());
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
        let mut g = gen();
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("aurora: {:?} por tick", t0.elapsed() / 300);
    }
}
