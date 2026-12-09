//! Modo `ciclico`: autómata cíclico de N estados (genera espirales). Sin
//! reinicios: si se estanca (hash repetido) o pasan `max_generaciones` sin
//! perturbar, se aleatoriza un círculo pequeño (radio 4-8), como mucho uno
//! cada pocos segundos; de ahí nacen espirales nuevas que se propagan.

use super::super::entero_rango;
use super::{mezcla, pasos_a_dar, texto_param, ComunCtx, Generador, Rejilla, Rng};
use std::collections::VecDeque;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "estados",
    "umbral",
    "rango",
    "visibles",
    "rampa",
    "max_generaciones",
    "pasos_por_tick",
];

struct Ciclico {
    cols: usize,
    filas: usize,
    estados: u8,
    umbral: u32,
    rango: i32,
    visibles: u8,
    rampa: Vec<u8>,
    max_gen: u64,
    pasos: u32,
    /// Generaciones mínimas entre perturbaciones (unos 3 s).
    enfriamiento: u64,
    semilla: u64,
    reinicios: u64,
    gen: u64,
    ultima_pert: u64,
    a: Vec<u8>,
    b: Vec<u8>,
    /// Hashes de las últimas generaciones, para detectar estados repetidos.
    historia: VecDeque<u64>,
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let estados = entero_rango(p, "estados", 14, 3, 32, avisos) as u8;
    let rango = entero_rango(p, "rango", 1, 1, 4, avisos) as i32;
    let max_vec = ((2 * rango + 1) * (2 * rango + 1) - 1) as i64;
    let umbral = entero_rango(p, "umbral", 1, 1, max_vec, avisos) as u32;
    let visibles = entero_rango(p, "visibles", 5, 1, estados as i64, avisos) as u8;
    let max_gen = entero_rango(p, "max_generaciones", 1500, 10, 1_000_000, avisos) as u64;
    let pasos = entero_rango(p, "pasos_por_tick", 1, 1, 8, avisos) as u32;
    let rampa = texto_param(p, "rampa", ".:+*#", false, avisos);
    let (cols, filas) = (ctx.cols.max(1) as usize, ctx.filas.max(1) as usize);
    let mut c = Ciclico {
        cols,
        filas,
        estados,
        umbral,
        rango,
        visibles,
        rampa,
        max_gen,
        pasos,
        enfriamiento: (3 * ctx.fps.max(1) as u64 * pasos as u64).max(10),
        semilla: ctx.semilla,
        reinicios: 0,
        gen: 0,
        ultima_pert: 0,
        a: vec![0; cols * filas],
        b: vec![0; cols * filas],
        historia: VecDeque::with_capacity(32),
        ultimo: None,
    };
    c.sembrar();
    Box::new(c)
}

fn hash_estado(v: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &x in v {
        h = (h ^ x as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

impl Ciclico {
    fn sembrar(&mut self) {
        let mut rng = Rng::new(mezcla(
            self.semilla ^ self.reinicios.wrapping_mul(0xA5A5_1F1F),
        ));
        self.reinicios += 1;
        for c in self.a.iter_mut() {
            *c = (rng.sig() % self.estados as u64) as u8;
        }
        self.gen = 0;
        self.ultima_pert = 0;
        self.historia.clear();
    }

    /// Aleatoriza un círculo pequeño (radio 4-8) en un punto aleatorio.
    fn perturbar(&mut self) {
        let mut rng = Rng::new(mezcla(
            self.semilla ^ self.reinicios.wrapping_mul(0xA5A5_1F1F) ^ 0x5EED,
        ));
        self.reinicios += 1;
        let (cols, filas) = (self.cols as i32, self.filas as i32);
        let cx = (rng.sig() % cols as u64) as i32;
        let cy = (rng.sig() % filas as u64) as i32;
        let r = 4 + (rng.sig() % 5) as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= r * r {
                    let x = (cx + dx).rem_euclid(cols);
                    let y = (cy + dy).rem_euclid(filas);
                    self.a[(y * cols + x) as usize] = (rng.sig() % self.estados as u64) as u8;
                }
            }
        }
        self.ultima_pert = self.gen;
        self.historia.clear();
    }

    /// Avanza una generación; devuelve si hay que perturbar.
    fn paso(&mut self) -> bool {
        let (cols, filas) = (self.cols as i32, self.filas as i32);
        let n = self.estados;
        let r = self.rango;
        for y in 0..filas {
            for x in 0..cols {
                let s = self.a[(y * cols + x) as usize];
                let sig = if s + 1 == n { 0 } else { s + 1 };
                let mut cuenta = 0u32;
                'vec: for dy in -r..=r {
                    let yy = (y + dy).rem_euclid(filas);
                    for dx in -r..=r {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let xx = (x + dx).rem_euclid(cols);
                        if self.a[(yy * cols + xx) as usize] == sig {
                            cuenta += 1;
                            if cuenta >= self.umbral {
                                break 'vec;
                            }
                        }
                    }
                }
                self.b[(y * cols + x) as usize] = if cuenta >= self.umbral { sig } else { s };
            }
        }
        std::mem::swap(&mut self.a, &mut self.b);
        self.gen += 1;
        let h = hash_estado(&self.a);
        let repetido = self.historia.contains(&h);
        if self.historia.len() >= 30 {
            self.historia.pop_front();
        }
        self.historia.push_back(h);
        let libre = self.gen - self.ultima_pert >= self.enfriamiento;
        libre && (repetido || self.gen - self.ultima_pert >= self.max_gen)
    }
}

impl Generador for Ciclico {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        for _ in 0..(pasos_a_dar(self.ultimo, j) * self.pasos).min(8) {
            if self.paso() {
                self.perturbar();
            }
        }
        self.ultimo = Some(j);
        // Solo se dibujan los últimos `visibles` estados: el frente de la onda
        // y su estela; el resto queda negro.
        let corte = self.estados - self.visibles;
        let nr = self.rampa.len();
        for y in 0..self.filas {
            for x in 0..self.cols {
                let s = self.a[y * self.cols + x];
                if s < corte {
                    rej.set(x as i32, y as i32, b' ', 0);
                } else {
                    let i = (s - corte) as usize;
                    let ci = (i * nr / self.visibles as usize).min(nr - 1);
                    let nivel = 2 + (i * 4 / self.visibles as usize) as u8;
                    rej.set(x as i32, y as i32, self.rampa[ci], nivel);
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

    fn correr(p: &str, ticks: i64) -> Rejilla {
        let ctx = ComunCtx {
            cols: 40,
            filas: 24,
            semilla: 5,
            fps: 10,
        };
        let mut g = nuevo(&p.parse().unwrap(), &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(40, 24);
        for j in 0..ticks {
            g.calcular(j, &mut r);
        }
        r
    }

    #[test]
    fn determinista() {
        assert_eq!(correr("", 30).celdas, correr("", 30).celdas);
    }

    #[test]
    fn hay_celdas_visibles() {
        assert!(correr("", 10).celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn sin_saltos_bruscos() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 5,
            fps: 10,
        };
        let p: toml::Table =
            "estados = 3\numbral = 3\nvisibles = 2\npasos_por_tick = 2\nmax_generaciones = 100"
                .parse()
                .unwrap();
        let mut g = nuevo(&p, &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(120, 68);
        let mut ant: Vec<_> = Vec::new();
        let mut vacio = 0;
        for j in 0..5000 {
            g.calcular(j, &mut r);
            if j > 200 {
                let dif = r.celdas.iter().zip(&ant).filter(|(a, b)| a != b).count();
                // La onda en movimiento ya cambia ~25 % por tick (pasos_por_tick = 2).
                assert!(dif * 5 <= r.celdas.len() * 2, "salto en tick {j}: {dif}");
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
    fn avanza_estado_con_vecina_siguiente() {
        // Tres estados, rejilla 1x3 efectiva: una célula en 0 con vecina en 1 pasa a 1.
        let ctx = ComunCtx {
            cols: 3,
            filas: 3,
            semilla: 1,
            fps: 10,
        };
        let t: toml::Table = "estados = 3".parse().unwrap();
        let mut c = Ciclico {
            cols: 3,
            filas: 3,
            estados: 3,
            umbral: 1,
            rango: 1,
            visibles: 3,
            rampa: b".".to_vec(),
            max_gen: 100,
            pasos: 1,
            enfriamiento: 30,
            semilla: ctx.semilla,
            reinicios: 0,
            gen: 0,
            ultima_pert: 0,
            a: vec![0; 9],
            b: vec![0; 9],
            historia: VecDeque::new(),
            ultimo: None,
        };
        let _ = t;
        c.a[4] = 1;
        c.paso();
        // Las vecinas en 0 con una vecina en 1 pasan a 1; la célula en 1 no tiene vecina en 2.
        assert_eq!(c.a[0], 1);
        assert_eq!(c.a[4], 1);
    }
}
