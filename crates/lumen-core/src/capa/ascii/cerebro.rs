//! Modo `cerebro`: Brian's Brain (apagada, encendida, apagándose).
//!
//! Una apagada nace con exactamente 2 vecinas encendidas; toda encendida
//! pasa a apagándose y esta a apagada. Rejilla toroidal, siembra por manchas.
//! Nunca se reinicia: si la población baja o se estanca, una "lluvia de
//! semillas" siembra una mancha pequeña en una zona vacía cada cierto tiempo.

use super::{
    hash, num_rango, pasos_a_dar, texto_param, ComunCtx, Generador, Rejilla, Rng,
};

/// Claves TOML propias de este modo (el aviso de desconocidas las consulta).
pub(crate) const CLAVES: &[&str] = &[
    "densidad_inicial",
    "poblacion_objetivo",
    "intervalo",
    "encendida",
    "apagandose",
];

const HISTORIA: usize = 30;
const OFF: u8 = 0;
const ON: u8 = 1;
const DYING: u8 = 2;

struct Cerebro {
    cols: usize,
    filas: usize,
    semilla: u64,
    densidad: f64,
    /// Población mínima (fracción de celdas) bajo la que se siembra.
    objetivo: f64,
    /// Generaciones mínimas entre dos siembras.
    intervalo: u64,
    encendida: u8,
    apagandose: u8,
    celdas: Vec<u8>,
    sig: Vec<u8>,
    generacion: u64,
    siembras: i64,
    desde_siembra: u64,
    historia: [u64; HISTORIA],
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let densidad = num_rango(p, "densidad_inicial", 0.15, 0.0, 1.0, avisos);
    let objetivo = num_rango(p, "poblacion_objetivo", 0.03, 0.0, 1.0, avisos);
    let intervalo = (num_rango(p, "intervalo", 2.0, 0.1, 600.0, avisos) * ctx.fps as f64)
        .round()
        .max(1.0) as u64;
    let encendida = texto_param(p, "encendida", "o", false, avisos)[0];
    let apagandose = texto_param(p, "apagandose", ".", false, avisos)[0];
    let (cols, filas) = (ctx.cols.max(1) as usize, ctx.filas.max(1) as usize);
    let n = cols * filas;
    let mut c = Cerebro {
        cols,
        filas,
        semilla: ctx.semilla,
        densidad,
        objetivo,
        intervalo,
        encendida,
        apagandose,
        celdas: vec![OFF; n],
        sig: vec![OFF; n],
        generacion: 0,
        siembras: 0,
        desde_siembra: intervalo,
        historia: [0; HISTORIA],
        ultimo: None,
    };
    c.sembrar();
    Box::new(c)
}

impl Cerebro {
    fn sembrar(&mut self) {
        let mut rng = Rng::new(hash(self.semilla, 0, 0xB7A1, 0));
        let (c, f) = (self.cols as i64, self.filas as i64);
        let manchas = ((c * f) / 900).max(2);
        for _ in 0..manchas {
            let (cx, cy) = ((rng.f64() * c as f64) as i64, (rng.f64() * f as f64) as i64);
            let r = rng.entre(3.0, 7.0);
            let ri = r.ceil() as i64;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    if ((dx * dx + dy * dy) as f64) <= r * r && rng.f64() < self.densidad {
                        let x = (cx + dx).rem_euclid(c);
                        let y = (cy + dy).rem_euclid(f);
                        let r = rng.f64();
                        self.celdas[(y * c + x) as usize] = if r < 0.7 { ON } else { DYING };
                    }
                }
            }
        }
    }

    /// Siembra una mancha pequeña (radio 3-6) en la zona más vacía de unos
    /// cuantos candidatos aleatorios.
    fn sembrar_mancha(&mut self) {
        self.siembras += 1;
        let mut rng = Rng::new(hash(self.semilla, self.siembras, 0xB7A1, 1));
        let (c, f) = (self.cols as i64, self.filas as i64);
        let mut mejor = (usize::MAX, 0i64, 0i64);
        for _ in 0..12 {
            let (cx, cy) = ((rng.f64() * c as f64) as i64, (rng.f64() * f as f64) as i64);
            let mut vivas = 0;
            for dy in -6..=6i64 {
                for dx in -6..=6i64 {
                    let i = (cy + dy).rem_euclid(f) * c + (cx + dx).rem_euclid(c);
                    vivas += (self.celdas[i as usize] != OFF) as usize;
                }
            }
            if vivas < mejor.0 {
                mejor = (vivas, cx, cy);
            }
        }
        let (_, cx, cy) = mejor;
        let r = rng.entre(3.0, 6.0);
        let ri = r.ceil() as i64;
        let dens = self.densidad.max(0.3);
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if ((dx * dx + dy * dy) as f64) <= r * r && rng.f64() < dens {
                    let i = ((cy + dy).rem_euclid(f) * c + (cx + dx).rem_euclid(c)) as usize;
                    self.celdas[i] = if rng.f64() < 0.7 { ON } else { DYING };
                }
            }
        }
    }

    fn paso(&mut self) {
        let (c, f) = (self.cols, self.filas);
        for y in 0..f {
            let (ya, yb) = ((y + f - 1) % f * c, (y + 1) % f * c);
            let yc = y * c;
            for x in 0..c {
                let i = yc + x;
                self.sig[i] = match self.celdas[i] {
                    ON => DYING,
                    DYING => OFF,
                    _ => {
                        let (xa, xb) = ((x + c - 1) % c, (x + 1) % c);
                        let n = [
                            ya + xa,
                            ya + x,
                            ya + xb,
                            yc + xa,
                            yc + xb,
                            yb + xa,
                            yb + x,
                            yb + xb,
                        ]
                        .iter()
                        .filter(|&&k| self.celdas[k] == ON)
                        .count();
                        if n == 2 {
                            ON
                        } else {
                            OFF
                        }
                    }
                };
            }
        }
        std::mem::swap(&mut self.celdas, &mut self.sig);
        self.generacion += 1;
    }

    fn avanzar(&mut self) {
        self.paso();
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut pob = 0;
        for (i, &v) in self.celdas.iter().enumerate() {
            if v != OFF {
                pob += 1;
                h = (h ^ (i as u64 * 3 + v as u64)).wrapping_mul(0x0000_0100_0000_01B3);
                h ^= h >> 29;
            }
        }
        let vacia = pob == 0;
        let repetido = self.generacion >= HISTORIA as u64 && self.historia.contains(&h);
        self.historia[(self.generacion % HISTORIA as u64) as usize] = h;
        self.desde_siembra += 1;
        let escasa = (pob as f64) < self.objetivo * self.celdas.len() as f64;
        if (escasa || repetido || vacia) && self.desde_siembra >= self.intervalo {
            self.desde_siembra = 0;
            self.sembrar_mancha();
        }
    }
}

impl Generador for Cerebro {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        for _ in 0..pasos_a_dar(self.ultimo, j) {
            if self.ultimo.is_some() {
                self.avanzar();
            }
        }
        self.ultimo = Some(j);
        for y in 0..self.filas {
            for x in 0..self.cols {
                match self.celdas[y * self.cols + x] {
                    ON => rej.set(x as i32, y as i32, self.encendida, 8),
                    DYING => rej.set(x as i32, y as i32, self.apagandose, 3),
                    _ => rej.set(x as i32, y as i32, b' ', 0),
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

    fn gen(semilla: u64) -> (Box<dyn Generador>, Rejilla) {
        let ctx = ComunCtx {
            cols: 40,
            filas: 24,
            semilla,
            fps: 10,
        };
        (
            nuevo(&toml::Table::new(), &ctx, &mut Vec::new()),
            Rejilla::nueva(40, 24),
        )
    }

    #[test]
    fn determinista_y_visible() {
        let (mut a, mut ra) = gen(9);
        let (mut b, mut rb) = gen(9);
        for j in 0..40 {
            a.calcular(j, &mut ra);
            b.calcular(j, &mut rb);
            assert_eq!(ra.celdas, rb.celdas);
        }
        assert!(ra.celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn transiciones_de_estado() {
        let mut c = Cerebro {
            cols: 8,
            filas: 8,
            semilla: 1,
            densidad: 0.0,
            objetivo: 0.0,
            intervalo: 10,
            encendida: b'o',
            apagandose: b'.',
            celdas: vec![OFF; 64],
            sig: vec![OFF; 64],
            generacion: 0,
            siembras: 0,
            desde_siembra: 0,
            historia: [0; HISTORIA],
            ultimo: None,
        };
        c.celdas[3 * 8 + 2] = ON;
        c.celdas[3 * 8 + 4] = ON;
        c.paso();
        // La del centro tenía exactamente 2 encendidas vecinas: nace.
        assert_eq!(c.celdas[3 * 8 + 3], ON);
        assert_eq!(c.celdas[3 * 8 + 2], DYING);
        c.paso();
        assert_eq!(c.celdas[3 * 8 + 2], OFF);
    }

    /// Recorre muchos ticks: nunca un salto grande ni pantalla vacía mucho rato.
    #[test]
    fn nunca_se_reinicia() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 5,
            fps: 10,
        };
        let mut t = toml::Table::new();
        t.insert("densidad_inicial".into(), 0.4.into());
        let mut g = nuevo(&t, &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(120, 68);
        let n = r.celdas.len();
        let mut ant: Vec<super::super::Celda> = Vec::new();
        let (mut vacio, mut max_vacio, mut max_cambio) = (0, 0, 0.0f64);
        for j in 0..5000 {
            g.calcular(j, &mut r);
            if !ant.is_empty() {
                let cam = ant.iter().zip(&r.celdas).filter(|(a, b)| a != b).count();
                max_cambio = max_cambio.max(cam as f64 / n as f64);
            }
            ant.clone_from(&r.celdas);
            vacio = if r.celdas.iter().all(|c| c.1 == 0) {
                vacio + 1
            } else {
                0
            };
            max_vacio = max_vacio.max(vacio);
        }
        assert!(max_cambio <= 0.25, "salto del {max_cambio}");
        assert!(max_vacio <= 30, "{max_vacio} ticks vacía");
    }
}
