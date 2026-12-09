//! Modo `hormiga`: varias hormigas de Langton sobre una rejilla toroidal.
//!
//! Celda blanca: gira a la derecha; negra: a la izquierda; cada visita
//! invierte la celda. El brillo de cada celda sigue a la antigüedad de su
//! última visita. Nunca se reinicia: una celda invertida que lleva más de
//! `vida_rastro` pasos sin visitar se apaga gradualmente y vuelve a su
//! estado original, de modo que la pantalla nunca se llena.

use super::{entero_rango, hash, pasos_a_dar, ComunCtx, Generador, Rejilla, Rng};

/// Claves TOML propias de este modo (el aviso de desconocidas las consulta).
pub(crate) const CLAVES: &[&str] = &["hormigas", "pasos_por_tick", "vida_rastro"];

/// Antigüedad (pasos) sin visita a partir de la cual una celda vuelve a negro.
const SIN_VISITA: u32 = u32::MAX;

struct Hormiga {
    cols: usize,
    filas: usize,
    semilla: u64,
    n_hormigas: usize,
    por_tick: u32,
    /// Pasos sin visita tras los que una celda vuelve a su estado original.
    vida_rastro: u32,
    /// Color de cada celda: 0 blanca, 1 negra (invertida).
    estado: Vec<u8>,
    /// Paso de la última visita (`SIN_VISITA` si nunca).
    visita: Vec<u32>,
    /// (x, y, dirección 0..4) de cada hormiga.
    hormigas: Vec<(usize, usize, u8)>,
    paso: u32,
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let n_hormigas = entero_rango(p, "hormigas", 3, 1, 16, avisos) as usize;
    let por_tick = entero_rango(p, "pasos_por_tick", 4, 1, 1000, avisos) as u32;
    let vida_rastro = entero_rango(p, "vida_rastro", 3000, 100, 2_000_000_000, avisos) as u32;
    let (cols, filas) = (ctx.cols.max(1) as usize, ctx.filas.max(1) as usize);
    let mut h = Hormiga {
        cols,
        filas,
        semilla: ctx.semilla,
        n_hormigas,
        por_tick,
        vida_rastro,
        estado: vec![0; cols * filas],
        visita: vec![SIN_VISITA; cols * filas],
        hormigas: Vec::new(),
        paso: 0,
        ultimo: None,
    };
    h.sembrar();
    Box::new(h)
}

impl Hormiga {
    fn sembrar(&mut self) {
        let mut rng = Rng::new(hash(self.semilla, 0, 0x4A, 0));
        self.hormigas.clear();
        let (c, f) = (self.cols as f64, self.filas as f64);
        for _ in 0..self.n_hormigas {
            // Dispersas por la zona central.
            let x = (c * rng.entre(0.15, 0.85)) as usize;
            let y = (f * rng.entre(0.15, 0.85)) as usize;
            self.hormigas.push((
                x.min(self.cols - 1),
                y.min(self.filas - 1),
                (rng.sig() % 4) as u8,
            ));
        }
    }

    /// Avanza un paso de todas las hormigas.
    fn paso_hormigas(&mut self) {
        self.paso = self.paso.wrapping_add(1);
        let (c, f) = (self.cols, self.filas);
        for h in self.hormigas.iter_mut() {
            let i = h.1 * c + h.0;
            // Blanca: derecha; negra: izquierda.
            h.2 = if self.estado[i] == 0 {
                (h.2 + 1) % 4
            } else {
                (h.2 + 3) % 4
            };
            self.estado[i] ^= 1;
            self.visita[i] = self.paso;
            match h.2 {
                0 => h.1 = (h.1 + f - 1) % f,
                1 => h.0 = (h.0 + 1) % c,
                2 => h.1 = (h.1 + 1) % f,
                _ => h.0 = (h.0 + c - 1) % c,
            }
        }
    }
}

impl Generador for Hormiga {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let n = pasos_a_dar(self.ultimo, j);
        let primero = self.ultimo.is_none();
        self.ultimo = Some(j);
        // Primer tick: solo se dibuja la siembra.
        let n = if primero { 0 } else { n };
        for _ in 0..n {
            for _ in 0..self.por_tick {
                self.paso_hormigas();
            }
        }
        let ventana = (self.vida_rastro / 3).max(1);
        rej.limpiar();
        for y in 0..self.filas {
            for x in 0..self.cols {
                let i = y * self.cols + x;
                let v = self.visita[i];
                if v == SIN_VISITA {
                    continue;
                }
                let edad = self.paso.wrapping_sub(v);
                if edad >= self.vida_rastro {
                    // Decaimiento completo: vuelve a su estado original.
                    self.estado[i] = 0;
                    self.visita[i] = SIN_VISITA;
                    continue;
                }
                // Antigüedad en escala logarítmica (bloques de 16 pasos).
                let mut b = 31 - (edad / 16 + 1).leading_zeros();
                let resto = self.vida_rastro - edad;
                // Últimos pasos de vida: se apaga pasando por niveles tenues.
                let tope = if resto < ventana {
                    b = b.max(7 * (ventana - resto) / ventana);
                    1 + (resto as u64 * 6 / ventana as u64) as u32
                } else {
                    8
                };
                if self.estado[i] == 1 {
                    let nivel = 7u32.saturating_sub(b).max(2).min(tope) as u8;
                    let ch = match b {
                        0..=1 => b'#',
                        2..=3 => b'+',
                        4..=5 => b':',
                        _ => b'.',
                    };
                    rej.set(x as i32, y as i32, ch, nivel);
                } else if b < 4 {
                    rej.set(x as i32, y as i32, b'.', (4 - b) as u8);
                }
            }
        }
        for &(x, y, _) in &self.hormigas {
            rej.set(x as i32, y as i32, b'@', 8);
        }
    }

    fn anima(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(extra: &str, semilla: u64) -> (Box<dyn Generador>, Rejilla) {
        let t: toml::Table = extra.parse().unwrap();
        let ctx = ComunCtx {
            cols: 40,
            filas: 24,
            semilla,
            fps: 10,
        };
        (nuevo(&t, &ctx, &mut Vec::new()), Rejilla::nueva(40, 24))
    }

    #[test]
    fn determinista_y_visible() {
        let (mut a, mut ra) = gen("", 4);
        let (mut b, mut rb) = gen("", 4);
        for j in 0..60 {
            a.calcular(j, &mut ra);
            b.calcular(j, &mut rb);
            assert_eq!(ra.celdas, rb.celdas);
        }
        assert!(ra.celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn una_hormiga_primeros_pasos() {
        let (_, _) = gen("", 1);
        let mut h = Hormiga {
            cols: 10,
            filas: 10,
            semilla: 1,
            n_hormigas: 1,
            por_tick: 1,
            vida_rastro: 1000,
            estado: vec![0; 100],
            visita: vec![SIN_VISITA; 100],
            hormigas: vec![(5, 5, 0)],
            paso: 0,
            ultimo: None,
        };
        h.paso_hormigas();
        // Blanca: gira a la derecha (este), invierte y avanza.
        assert_eq!(h.estado[5 * 10 + 5], 1);
        assert_eq!(h.hormigas[0], (6, 5, 1));
    }

    /// Recorre muchos ticks: nunca un salto grande ni pantalla llena.
    #[test]
    fn decae_sin_saltos_ni_llenarse() {
        let (cols, filas) = (120, 68);
        let t: toml::Table = "vida_rastro = 2000".parse().unwrap();
        let ctx = ComunCtx {
            cols,
            filas,
            semilla: 5,
            fps: 15,
        };
        let mut g = nuevo(&t, &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(cols, filas);
        let n = r.celdas.len();
        let mut ant: Vec<super::super::Celda> = Vec::new();
        let (mut max_cambio, mut max_vis) = (0.0f64, 0.0f64);
        for j in 0..5000 {
            g.calcular(j, &mut r);
            if !ant.is_empty() {
                let cam = ant.iter().zip(&r.celdas).filter(|(a, b)| a != b).count();
                max_cambio = max_cambio.max(cam as f64 / n as f64);
            }
            ant.clone_from(&r.celdas);
            let vis = r.celdas.iter().filter(|c| c.1 > 0).count();
            max_vis = max_vis.max(vis as f64 / n as f64);
            assert!(vis > 0, "pantalla vacía en el tick {j}");
        }
        assert!(max_cambio <= 0.25, "salto del {max_cambio}");
        assert!(max_vis < 0.9, "pantalla llena: {max_vis}");
    }
}
