//! Modo `acuario`: peces ASCII que cruzan la pantalla, burbujas que suben,
//! algas que se mecen y arena abajo. Todo es función pura del tick: la posición
//! de cada pez sale de (t + desfase) módulo su ciclo, y los atributos del ciclo
//! (especie, sentido, carril) de un hash, así que nunca hay saltos visibles.

use super::{entero_rango, hash, mezcla, num_rango, unitario, ComunCtx, Generador, Rejilla};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["peces", "burbujas", "algas", "velocidad", "suelo"];

/// Margen fuera de pantalla por cada lado (mayor que el pez más ancho).
const MARGEN: f64 = 26.0;
/// Valor en [0, 1) independiente derivado de un hash y un índice.
fn unit2(h: u64, k: u64) -> f64 {
    unitario(mezcla(h ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
}

/// Vida (s) de las burbujas de la boca.
const VIDA_BOCA: f64 = 5.5;
/// Fuentes de burbujas en el fondo y burbujas por fuente.
const FUENTES: i64 = 5;
const POR_FUENTE: i64 = 3;

/// Peces mirando a la derecha (cola a la izquierda, ojo y boca delante),
/// dibujo original. De menor a mayor.
const ESPECIES: &[&[&str]] = &[
    &["><>"],
    &["><(((o>"],
    &["    /\\   ", "><((((o>"],
    &["   /\\   ", "><(  o>", "   \\/   "],
    &[
        "      __,-.       ",
        "   ,-'      `-.   ",
        "><(          o )>",
        "   `-.______,-'   ",
    ],
    &[" .-^-.  ", "{(    o) ", " `-v-'  "],
];

/// Cambia izquierda por derecha al reflejar un dibujo.
fn espejo(c: u8) -> u8 {
    match c {
        b'<' => b'>',
        b'>' => b'<',
        b'(' => b')',
        b')' => b'(',
        b'{' => b'}',
        b'}' => b'{',
        b'/' => b'\\',
        b'\\' => b'/',
        b'[' => b']',
        b']' => b'[',
        b'`' => b'\'',
        b'\'' => b'`',
        otro => otro,
    }
}

/// Dibujo con sus dos orientaciones: líneas de igual ancho.
struct Sprite {
    ancho: usize,
    der: Vec<Vec<u8>>,
    izq: Vec<Vec<u8>>,
}

fn crear_sprite(arte: &[&str]) -> Sprite {
    let ancho = arte.iter().map(|l| l.len()).max().unwrap_or(0);
    let der: Vec<Vec<u8>> = arte
        .iter()
        .map(|l| {
            let mut v = l.as_bytes().to_vec();
            v.resize(ancho, b' ');
            v
        })
        .collect();
    let izq = der
        .iter()
        .map(|l| l.iter().rev().map(|&c| espejo(c)).collect())
        .collect();
    Sprite { ancho, der, izq }
}

/// Atributos fijos de cada pez (los del ciclo salen del hash).
struct Pez {
    /// Profundidad 0 (cerca) a 1 (al fondo).
    z: f64,
    /// Duración del ciclo en segundos.
    ciclo: f64,
    desfase: f64,
    fase_vaiven: f64,
    nivel: u8,
    /// Carril propio: fila inicial y alto (los carriles no se solapan).
    banda_ini: f64,
    banda_h: f64,
    /// Periodo y desfase de las burbujas que suelta por la boca.
    boca_cada: f64,
    boca_desfase: f64,
}

/// Posición de un pez en un instante.
struct Estado {
    x: f64,
    y: i32,
    sp: usize,
    der: bool,
}

struct Acuario {
    fps: u32,
    semilla: u64,
    vel: f64,
    burbujas: bool,
    /// Fila de la arena (última fila dibujada).
    fondo: i32,
    algas: Vec<(i32, i32, f64)>,
    peces: Vec<Pez>,
    sprites: Vec<Sprite>,
}

fn mcd(a: usize, b: usize) -> usize {
    if b == 0 {
        a
    } else {
        mcd(b, a % b)
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let n_peces = entero_rango(p, "peces", 12, 0, 40, avisos);
    let n_algas = entero_rango(p, "algas", 6, 0, 40, avisos);
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let burbujas = match p.get("burbujas") {
        None => true,
        Some(v) => v.as_bool().unwrap_or_else(|| {
            avisos.push("burbujas: se esperaba true/false, se usa true".into());
            true
        }),
    };
    let suelo = num_rango(p, "suelo", 0.88, 0.5, 1.0, avisos);
    let fondo = ((suelo * ctx.filas as f64).round() as i32 - 1).clamp(8, ctx.filas - 1);
    let s = ctx.semilla;
    let cols = ctx.cols as f64;

    let mut peces: Vec<Pez> = (0..n_peces)
        .map(|i| {
            let z = unitario(hash(s, i, -1, 0));
            // Los del fondo van más lentos y más tenues.
            let v = 3.5 + 5.5 * (1.0 - z);
            Pez {
                z,
                ciclo: (cols + 2.0 * MARGEN) / v,
                desfase: unitario(hash(s, i, -2, 0)),
                fase_vaiven: unitario(hash(s, i, -3, 0)) * TAU,
                nivel: 2 + ((1.0 - z) * 5.0).round() as u8,
                banda_ini: 0.0,
                banda_h: 1.0,
                boca_cada: 7.0 + 6.0 * unitario(hash(s, i, -10, 0)),
                boca_desfase: 20.0 * unitario(hash(s, i, -11, 0)),
            }
        })
        .collect();
    // Orden de dibujo: primero los del fondo.
    peces.sort_by(|a, b| b.z.total_cmp(&a.z));
    // Carriles disjuntos repartidos en vertical, asignados con un paso
    // coprimo para que no queden ordenados por profundidad.
    let n = peces.len().max(1);
    let tope = 1.0;
    let total = (fondo as f64 - 4.0 - tope).max(1.0);
    let banda_h = (total / n as f64).max(1.0);
    let paso = (n / 2 + 1..n + n / 2 + 2)
        .find(|&k| mcd(k, n) == 1)
        .unwrap_or(1);
    for (i, pez) in peces.iter_mut().enumerate() {
        pez.banda_ini = tope + ((i * paso) % n) as f64 * banda_h;
        pez.banda_h = banda_h;
    }

    let algas = (0..n_algas)
        .map(|i| {
            let h = hash(s, i, -4, 0);
            let x = (unitario(h) * cols) as i32;
            let alto = 6 + (unit2(h, 9) * 8.0) as i32;
            (x, alto, unit2(h, 21) * TAU)
        })
        .collect();

    Box::new(Acuario {
        fps: ctx.fps,
        semilla: s,
        vel,
        burbujas,
        fondo,
        algas,
        peces,
        sprites: ESPECIES.iter().map(|a| crear_sprite(a)).collect(),
    })
}

impl Acuario {
    fn arena(&self, rej: &mut Rejilla) {
        let cols = rej.cols;
        let fondo = self.fondo;
        for x in 0..cols {
            let h = hash(self.semilla, x as i64, -5, 0);
            let c = b".:,._~"[(h % 6) as usize];
            rej.set(x, fondo, c, 3);
            if (h >> 8).is_multiple_of(5) {
                rej.set(x, fondo - 1, b".,`"[((h >> 16) % 3) as usize], 2);
            }
        }
        // Algunas piedras.
        for k in 0..(cols / 25).max(1) {
            let h = hash(self.semilla, k as i64, -6, 0);
            let x = (unitario(h) * (cols - 4).max(1) as f64) as i32 + 1;
            if h >> 40 & 1 == 0 {
                rej.set(x, fondo - 1, b'(', 4);
                rej.set(x + 1, fondo - 1, b'_', 4);
                rej.set(x + 2, fondo - 1, b')', 4);
            } else {
                rej.set(x, fondo - 1, b'o', 4);
                rej.set(x + 1, fondo - 1, b'O', 4);
            }
        }
    }

    fn algas(&self, ts: f64, rej: &mut Rejilla) {
        let suelo = self.fondo - 1;
        for &(x, alto, fase) in &self.algas {
            for r in 1..=alto {
                let k = r as f64 / alto as f64;
                let dx = ((ts * 0.9 + fase + r as f64 * 0.55).sin() * k * 2.4).round() as i32;
                let c = if r % 2 == 0 { b'(' } else { b')' };
                rej.set(x + dx, suelo - r + 1, c, 3);
            }
        }
    }

    fn burbujas(&self, ts: f64, rej: &mut Rejilla) {
        let cols = rej.cols;
        let recorrido = self.fondo as f64;
        for fte in 0..FUENTES {
            let hx = hash(self.semilla, fte, -7, 0);
            let xb = 2.0 + unitario(hx) * (cols - 4).max(1) as f64;
            let dur = 11.0 + unit2(hx, 10) * 6.0;
            for m in 0..POR_FUENTE {
                let fase = ts / dur + unit2(hx, 20) + m as f64 / POR_FUENTE as f64;
                let ciclo = fase.floor();
                let f = fase - ciclo;
                let hc = hash(self.semilla, fte * 8 + m, ciclo as i64, -8);
                let x0 = xb + (unitario(hc) - 0.5) * 3.0;
                let x = x0 + (f * TAU * 3.0 + unit2(hc, 9) * TAU).sin() * 1.2;
                // Nace tapada por la arena y sale por arriba.
                let y = (self.fondo + 1) as f64 - f * (recorrido + 2.0);
                let c = if f < 0.35 {
                    b'.'
                } else if f < 0.7 {
                    b'o'
                } else {
                    b'O'
                };
                if (y.floor() as i32) < self.fondo {
                    rej.set(x.round() as i32, y.floor() as i32, c, 5);
                }
            }
        }
    }

    /// Estado de un pez en el instante `ts`: función pura de (pez, ts).
    fn estado(&self, i: usize, pez: &Pez, ts: f64, cols: f64) -> Estado {
        let fase = ts / pez.ciclo + pez.desfase;
        let ciclo = fase.floor();
        let f = fase - ciclo;
        let h = hash(self.semilla, i as i64, ciclo as i64, 1);
        // Solo caben las especies que no superan su carril; las grandes,
        // más cerca (z bajo) y las pequeñas, al fondo.
        let cabe = |k: usize| self.sprites[k].der.len() as f64 <= pez.banda_h;
        let mut n = (0..self.sprites.len())
            .take_while(|&k| cabe(k))
            .count()
            .max(1);
        if pez.z > 0.6 {
            n = n.min(3);
        }
        let sp = (unit2(h, 3).powf(1.5) * n as f64) as usize;
        let der = (h >> 20) & 1 == 0;
        let w = self.sprites[sp].ancho as f64;
        let recorrido = cols + 2.0 * MARGEN;
        let x = if der {
            -MARGEN + f * recorrido - w
        } else {
            cols + MARGEN - f * recorrido
        };
        let slack = (pez.banda_h - self.sprites[sp].der.len() as f64).max(0.0);
        let sube = 0.5 + 0.5 * (ts * 0.25 + pez.fase_vaiven).sin();
        let y = (pez.banda_ini + slack * sube).floor() as i32;
        Estado { x, y, sp, der }
    }

    fn peces(&self, ts: f64, rej: &mut Rejilla) {
        let cols = rej.cols as f64;
        for (i, pez) in self.peces.iter().enumerate() {
            let e = self.estado(i, pez, ts, cols);
            let sp = &self.sprites[e.sp];
            let lineas = if e.der { &sp.der } else { &sp.izq };
            let x0 = e.x.round() as i32;
            for (dy, linea) in lineas.iter().enumerate() {
                for (dx, &c) in linea.iter().enumerate() {
                    if c != b' ' {
                        rej.set(x0 + dx as i32, e.y + dy as i32, c, pez.nivel);
                    }
                }
            }
        }
    }

    /// Burbujas que cada pez suelta de vez en cuando por la boca: nacen donde
    /// estaba el pez en ese instante y suben.
    fn burbujas_boca(&self, ts: f64, rej: &mut Rejilla) {
        let cols = rej.cols as f64;
        for (i, pez) in self.peces.iter().enumerate() {
            let m0 = ((ts - pez.boca_desfase) / pez.boca_cada).floor() as i64;
            for m in [m0 - 1, m0] {
                let hm = hash(self.semilla, i as i64, m, -12);
                if hm.is_multiple_of(2) {
                    continue;
                }
                let te = pez.boca_desfase + m as f64 * pez.boca_cada;
                let e = self.estado(i, pez, te, cols);
                let sp = &self.sprites[e.sp];
                let boca_x = if e.der {
                    e.x + sp.ancho as f64
                } else {
                    e.x - 1.0
                };
                let boca_y = e.y as f64 + (sp.der.len() / 2) as f64;
                if boca_x < 0.0 || boca_x >= cols {
                    continue;
                }
                for k in 0..3 {
                    let edad = ts - te - k as f64 * 0.7;
                    if !(0.0..VIDA_BOCA).contains(&edad) {
                        continue;
                    }
                    let f = edad / VIDA_BOCA;
                    let x = boca_x + (edad * 2.3 + k as f64).sin() * 0.9;
                    let y = boca_y - 0.5 - edad * 3.0;
                    let c = if f < 0.35 {
                        b'.'
                    } else if f < 0.7 {
                        b'o'
                    } else {
                        b'O'
                    };
                    // Nace con un fundido: primero un `.` tenue.
                    let (c, nivel) = if edad < 0.5 {
                        (b'.', 1)
                    } else {
                        (c, pez.nivel.min(5))
                    };
                    rej.set(x.round() as i32, y.floor() as i32, c, nivel);
                }
            }
        }
    }
}

impl Generador for Acuario {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let ts = j as f64 / self.fps as f64 * self.vel;
        rej.limpiar();
        self.algas(ts, rej);
        self.peces(ts, rej);
        if self.burbujas {
            self.burbujas_boca(ts, rej);
            self.burbujas(ts, rej);
        }
        self.arena(rej);
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let t: toml::Table = extra.parse().unwrap();
        nuevo(&t, &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_suave() {
        let (mut a, mut b) = (gen_con(""), gen_con(""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        let mut prev = ra.celdas.clone();
        for j in 31..60 {
            a.calcular(j, &mut ra);
            let cambian = ra.celdas.iter().zip(&prev).filter(|(x, y)| x != y).count();
            assert!(cambian * 100 < vis * 50, "cambian {cambian} de {vis}");
            prev = ra.celdas.clone();
        }
    }

    #[test]
    fn espejo_es_involutivo_y_ancho_uniforme() {
        for arte in ESPECIES {
            let s = crear_sprite(arte);
            assert!(s.der.iter().all(|l| l.len() == s.ancho));
            let doble: Vec<Vec<u8>> = s
                .izq
                .iter()
                .map(|l| l.iter().rev().map(|&c| espejo(c)).collect())
                .collect();
            assert_eq!(doble, s.der);
        }
    }

    #[test]
    fn ojo_en_la_mitad_delantera() {
        for arte in ESPECIES {
            let s = crear_sprite(arte);
            let ojos: Vec<usize> = s
                .der
                .iter()
                .flat_map(|l| {
                    l.iter()
                        .enumerate()
                        .filter(|(_, &c)| c == b'o')
                        .map(|(i, _)| i)
                })
                .collect();
            // Los que tienen ojo lo llevan en la mitad derecha (cabeza en +x).
            assert!(ojos.iter().all(|&i| i * 2 >= s.ancho), "{arte:?}");
        }
    }

    #[test]
    fn por_debajo_del_suelo_queda_vacio() {
        let mut g = gen_con("");
        let mut r = Rejilla::nueva(120, 68);
        for j in [0, 9, 60, 200] {
            g.calcular(j, &mut r);
            // suelo = 0.88 → arena en la fila 59.
            assert!(r.celdas[60 * 120..].iter().all(|c| c.1 == 0));
            assert!(r.celdas[..60 * 120].iter().any(|c| c.1 >= 6));
        }
    }

    #[test]
    fn anima_segun_velocidad() {
        assert!(gen_con("").anima());
        assert!(!gen_con("velocidad = 0.0").anima());
    }
}
