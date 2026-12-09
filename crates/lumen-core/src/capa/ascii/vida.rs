//! Modo `vida`: autómata tipo Vida con regla parametrizable (`B3/S23`).
//!
//! Rejilla toroidal, siembra por manchas (quedan zonas negras y surgen
//! planeadores) y estela al morir. Nunca se reinicia: una "lluvia de
//! semillas" siembra manchas pequeñas en zonas vacías cuando la población
//! baja o la vida se estanca; una erosión lenta rompe lo que lleva mucho
//! sin cambiar y, opcionalmente, un borrado periódico apaga zonas pequeñas.

use super::{
    entero_rango, hash, num_rango, pasos_a_dar, texto_param, ComunCtx, Generador, Rejilla, Rng,
};

/// Claves TOML propias de este modo (el aviso de desconocidas las consulta).
pub(crate) const CLAVES: &[&str] = &[
    "reglas",
    "densidad_inicial",
    "estela",
    "poblacion_objetivo",
    "intervalo",
    "borrado",
    "viva",
    "rastro",
    "siembra",
];

/// Generaciones recordadas para detectar estados repetidos.
const HISTORIA: usize = 30;

/// Lado (celdas) de los bloques en que se vigila la repetición.
const BLOQUE: usize = 8;
/// Generaciones recordadas por bloque para detectar periodos cortos.
const PERIODOS: usize = 16;
/// Hash de un bloque sin células vivas.
const BLOQUE_VACIO: u64 = 0xCBF2_9CE4_8422_2325;
/// Segundos que un bloque debe repetirse para ser perturbado.
const SEG_REPETIDO: u64 = 30;
/// Segundos mínimos entre dos perturbaciones.
const SEG_PAUSA: u64 = 3;

/// Máscaras de vecinos (bit n = n vecinas) de nacimiento y supervivencia.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Regla {
    nace: u16,
    sobrevive: u16,
}

const CONWAY: Regla = Regla {
    nace: 1 << 3,
    sobrevive: (1 << 2) | (1 << 3),
};

/// Parsea `B3/S23` (en cualquier orden, mayúsculas o minúsculas).
fn parsear_regla(s: &str) -> Option<Regla> {
    let (mut nace, mut sobrevive) = (None, None);
    for parte in s.split('/') {
        let parte = parte.trim();
        let mut it = parte.chars();
        let tipo = it.next()?.to_ascii_lowercase();
        let mut mascara = 0u16;
        for c in it {
            let d = c.to_digit(10).filter(|d| *d <= 8)?;
            mascara |= 1 << d;
        }
        match tipo {
            'b' if nace.is_none() => nace = Some(mascara),
            's' if sobrevive.is_none() => sobrevive = Some(mascara),
            _ => return None,
        }
    }
    Some(Regla {
        nace: nace?,
        sobrevive: sobrevive?,
    })
}

struct Vida {
    cols: usize,
    filas: usize,
    semilla: u64,
    regla: Regla,
    densidad: f64,
    estela: u8,
    /// Población mínima (fracción de celdas) bajo la que se siembra.
    objetivo: f64,
    /// Generaciones mínimas entre dos siembras.
    intervalo: u64,
    /// Generaciones entre borrados de una zona pequeña (0 = sin borrado).
    borrado: u64,
    viva: u8,
    rastro: Vec<u8>,
    centro: bool,
    /// 1 = viva.
    celdas: Vec<u8>,
    sig: Vec<u8>,
    /// Generaciones que le quedan de estela a cada célula muerta.
    resto: Vec<u8>,
    /// Bloques por fila / columna de la vigilancia de repeticiones.
    bcols: usize,
    /// Hash de cada bloque en las últimas `PERIODOS` generaciones.
    bhist: Vec<u64>,
    /// Hash actual de cada bloque (se reutiliza en cada generación).
    bhash: Vec<u64>,
    /// Generaciones seguidas que cada bloque lleva repitiéndose.
    brepite: Vec<u32>,
    /// Generaciones de repetición para perturbar y pausa entre perturbaciones.
    umbral_rep: u32,
    pausa: u64,
    desde_erosion: u64,
    erosiones: i64,
    generacion: u64,
    siembras: i64,
    borrados: i64,
    desde_siembra: u64,
    desde_borrado: u64,
    historia: [u64; HISTORIA],
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let regla = match p.get("reglas") {
        None => CONWAY,
        Some(v) => match v.as_str().and_then(parsear_regla) {
            Some(r) => r,
            None => {
                avisos.push("reglas: notación inválida (use \"B3/S23\"), se usa \"B3/S23\"".into());
                CONWAY
            }
        },
    };
    let densidad = num_rango(p, "densidad_inicial", 0.3, 0.0, 1.0, avisos);
    let estela = entero_rango(p, "estela", 4, 0, 8, avisos) as u8;
    let objetivo = num_rango(p, "poblacion_objetivo", 0.04, 0.0, 1.0, avisos);
    let intervalo = (num_rango(p, "intervalo", 2.0, 0.1, 600.0, avisos) * ctx.fps as f64)
        .round()
        .max(1.0) as u64;
    let borrado =
        (num_rango(p, "borrado", 0.0, 0.0, 600.0, avisos) * ctx.fps as f64).round() as u64;
    let viva = texto_param(p, "viva", "o", false, avisos)[0];
    let rastro = texto_param(p, "rastro", "+:.", false, avisos);
    let centro = match p.get("siembra").map(|v| v.as_str()) {
        None | Some(Some("manchas")) => false,
        Some(Some("centro")) => true,
        Some(_) => {
            avisos.push("siembra: use \"manchas\" o \"centro\", se usa \"manchas\"".into());
            false
        }
    };
    let (cols, filas) = (ctx.cols.max(1) as usize, ctx.filas.max(1) as usize);
    let n = cols * filas;
    let nb = cols.div_ceil(BLOQUE) * filas.div_ceil(BLOQUE);
    let mut v = Vida {
        cols,
        filas,
        semilla: ctx.semilla,
        regla,
        densidad,
        estela,
        objetivo,
        intervalo,
        borrado,
        viva,
        rastro,
        centro,
        celdas: vec![0; n],
        sig: vec![0; n],
        resto: vec![0; n],
        bcols: cols.div_ceil(BLOQUE),
        bhist: vec![BLOQUE_VACIO; nb * PERIODOS],
        bhash: vec![BLOQUE_VACIO; nb],
        brepite: vec![0; nb],
        umbral_rep: (SEG_REPETIDO * ctx.fps as u64) as u32,
        pausa: SEG_PAUSA * ctx.fps as u64,
        desde_erosion: 0,
        erosiones: 0,
        generacion: 0,
        siembras: 0,
        borrados: 0,
        desde_siembra: intervalo,
        desde_borrado: 0,
        historia: [0; HISTORIA],
        ultimo: None,
    };
    v.sembrar();
    Box::new(v)
}

impl Vida {
    /// Siembra inicial (solo al crear el modo).
    fn sembrar(&mut self) {
        let mut rng = Rng::new(hash(self.semilla, 0, 0x51, 0));
        let (c, f) = (self.cols as i64, self.filas as i64);
        if self.centro {
            // Sopa pequeña en el centro.
            let (rx, ry) = ((c / 12).max(2), (f / 12).max(2));
            for y in f / 2 - ry..f / 2 + ry {
                for x in c / 2 - rx..c / 2 + rx {
                    if rng.f64() < self.densidad {
                        self.celdas[(y.rem_euclid(f) * c + x.rem_euclid(c)) as usize] = 1;
                    }
                }
            }
            return;
        }
        // Manchas circulares de sopa; el resto de la pantalla queda vacío.
        let manchas = ((c * f) / 900).max(2);
        for _ in 0..manchas {
            let (cx, cy) = ((rng.f64() * c as f64) as i64, (rng.f64() * f as f64) as i64);
            let r = rng.entre(3.0, 8.0);
            let ri = r.ceil() as i64;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    if ((dx * dx + dy * dy) as f64) <= r * r && rng.f64() < self.densidad {
                        let x = (cx + dx).rem_euclid(c);
                        let y = (cy + dy).rem_euclid(f);
                        self.celdas[(y * c + x) as usize] = 1;
                    }
                }
            }
        }
    }

    /// Siembra una mancha pequeña (sopa de radio 3-6) en la zona más vacía
    /// de unos cuantos candidatos aleatorios.
    fn sembrar_mancha(&mut self) {
        self.siembras += 1;
        let mut rng = Rng::new(hash(self.semilla, self.siembras, 0x51, 1));
        let (c, f) = (self.cols as i64, self.filas as i64);
        let mut mejor = (usize::MAX, 0i64, 0i64);
        for _ in 0..12 {
            let (cx, cy) = ((rng.f64() * c as f64) as i64, (rng.f64() * f as f64) as i64);
            let mut vivas = 0;
            for dy in -6..=6i64 {
                for dx in -6..=6i64 {
                    let i = (cy + dy).rem_euclid(f) * c + (cx + dx).rem_euclid(c);
                    vivas += self.celdas[i as usize] as usize;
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
                    self.celdas[i] = 1;
                    self.resto[i] = 0;
                }
            }
        }
    }

    /// Mata la célula `i` y las vivas de su entorno 3x3 (con estela).
    fn apagar_entorno(&mut self, i: usize) {
        let (c, f) = (self.cols, self.filas);
        let (x, y) = (i % c, i / c);
        for dy in 0..3 {
            for dx in 0..3 {
                let k = (y + f + dy - 1) % f * c + (x + c + dx - 1) % c;
                if self.celdas[k] == 1 {
                    self.celdas[k] = 0;
                    self.resto[k] = self.estela;
                }
            }
        }
    }

    /// Actualiza la vigilancia de bloques con los hashes de `bhash` y, si
    /// alguno lleva mucho repitiéndose (estático u oscilando con periodo
    /// corto), perturba el que más; como mucho una vez cada `pausa`.
    fn erosionar(&mut self) {
        let slot = (self.generacion % PERIODOS as u64) as usize;
        let mut peor = (0u32, usize::MAX);
        for b in 0..self.bhash.len() {
            let h = self.bhash[b];
            let hist = &mut self.bhist[b * PERIODOS..(b + 1) * PERIODOS];
            if h != BLOQUE_VACIO && hist.contains(&h) {
                self.brepite[b] += 1;
                if self.brepite[b] > peor.0 {
                    peor = (self.brepite[b], b);
                }
            } else {
                self.brepite[b] = 0;
            }
            hist[slot] = h;
        }
        if peor.0 < self.umbral_rep || self.desde_erosion < self.pausa {
            return;
        }
        self.desde_erosion = 0;
        self.erosiones += 1;
        let mut rng = Rng::new(hash(self.semilla, self.erosiones, 0xE2, 0));
        let b = peor.1;
        self.brepite[b] = 0;
        let (bx, by) = ((b % self.bcols) * BLOQUE, (b / self.bcols) * BLOQUE);
        // Una célula viva al azar del bloque (y su entorno 3x3) muere.
        let mut elegida = None;
        let inicio = (rng.sig() % (BLOQUE * BLOQUE) as u64) as usize;
        for k in 0..BLOQUE * BLOQUE {
            let k = (inicio + k) % (BLOQUE * BLOQUE);
            let (x, y) = (bx + k % BLOQUE, by + k / BLOQUE);
            if x < self.cols && y < self.filas && self.celdas[y * self.cols + x] == 1 {
                elegida = Some(y * self.cols + x);
                break;
            }
        }
        if let Some(i) = elegida {
            self.apagar_entorno(i);
        }
    }

    /// Apaga una zona circular pequeña (radio 3-6) en un punto aleatorio.
    fn borrar_mancha(&mut self) {
        self.borrados += 1;
        let mut rng = Rng::new(hash(self.semilla, self.borrados, 0xE2, 1));
        let (c, f) = (self.cols as i64, self.filas as i64);
        let (cx, cy) = ((rng.f64() * c as f64) as i64, (rng.f64() * f as f64) as i64);
        let r = rng.entre(3.0, 6.0);
        let ri = r.ceil() as i64;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if ((dx * dx + dy * dy) as f64) <= r * r {
                    let i = ((cy + dy).rem_euclid(f) * c + (cx + dx).rem_euclid(c)) as usize;
                    if self.celdas[i] == 1 {
                        self.celdas[i] = 0;
                        self.resto[i] = self.estela;
                    }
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
                let (xa, xb) = ((x + c - 1) % c, (x + 1) % c);
                let n = self.celdas[ya + xa]
                    + self.celdas[ya + x]
                    + self.celdas[ya + xb]
                    + self.celdas[yc + xa]
                    + self.celdas[yc + xb]
                    + self.celdas[yb + xa]
                    + self.celdas[yb + x]
                    + self.celdas[yb + xb];
                let i = yc + x;
                let viva = self.celdas[i] == 1;
                let mascara = if viva {
                    self.regla.sobrevive
                } else {
                    self.regla.nace
                };
                let ahora = (mascara >> n) & 1 == 1;
                self.sig[i] = ahora as u8;
                self.resto[i] = if ahora {
                    0
                } else if viva {
                    self.estela
                } else {
                    self.resto[i].saturating_sub(1)
                };
            }
        }
        std::mem::swap(&mut self.celdas, &mut self.sig);
        self.generacion += 1;
    }

    /// (hash del estado, población).
    fn hash_estado(&mut self) -> (u64, usize) {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut pob = 0;
        self.bhash.fill(BLOQUE_VACIO);
        for (i, &v) in self.celdas.iter().enumerate() {
            if v == 1 {
                pob += 1;
                h = (h ^ i as u64).wrapping_mul(0x0000_0100_0000_01B3);
                h ^= h >> 29;
                let b = (i / self.cols / BLOQUE) * self.bcols + i % self.cols / BLOQUE;
                let hb = (self.bhash[b] ^ i as u64).wrapping_mul(0x0000_0100_0000_01B3);
                self.bhash[b] = hb ^ (hb >> 29);
            }
        }
        (h, pob)
    }

    /// Avanza una generación; si la vida decae o se estanca, siembra una
    /// mancha pequeña (como mucho una por `intervalo`), sin reiniciar nada.
    fn avanzar(&mut self) {
        self.paso();
        let (h, pob) = self.hash_estado();
        let repetido = self.generacion >= HISTORIA as u64 && self.historia.contains(&h);
        self.historia[(self.generacion % HISTORIA as u64) as usize] = h;
        self.desde_siembra += 1;
        self.desde_borrado += 1;
        self.desde_erosion += 1;
        self.erosionar();
        if self.borrado > 0 && self.desde_borrado >= self.borrado {
            self.desde_borrado = 0;
            self.borrar_mancha();
        }
        let escasa = (pob as f64) < self.objetivo * self.celdas.len() as f64;
        if (escasa || repetido || pob == 0) && self.desde_siembra >= self.intervalo {
            self.desde_siembra = 0;
            self.sembrar_mancha();
        }
    }
}

impl Generador for Vida {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        for _ in 0..pasos_a_dar(self.ultimo, j) {
            // Primer tick: se dibuja la siembra sin avanzar.
            if self.ultimo.is_some() {
                self.avanzar();
            }
        }
        self.ultimo = Some(j);
        let n = self.rastro.len();
        let e = self.estela as usize;
        for y in 0..self.filas {
            for x in 0..self.cols {
                let i = y * self.cols + x;
                if self.celdas[i] == 1 {
                    rej.set(x as i32, y as i32, self.viva, 8);
                } else if self.resto[i] > 0 && e > 0 {
                    let r = self.resto[i] as usize; // 1..=e
                    let idx = ((e - r) * n / e).min(n - 1);
                    let nivel = 1 + (r * 4 / e) as u8;
                    rej.set(x as i32, y as i32, self.rastro[idx], nivel);
                } else {
                    rej.set(x as i32, y as i32, b' ', 0);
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
    use super::super::Celda;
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
        let (mut a, mut ra) = gen("", 5);
        let (mut b, mut rb) = gen("", 5);
        for j in 0..40 {
            a.calcular(j, &mut ra);
            b.calcular(j, &mut rb);
            assert_eq!(ra.celdas, rb.celdas);
        }
        assert!(ra.celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn parsea_reglas() {
        assert_eq!(parsear_regla("B3/S23"), Some(CONWAY));
        assert_eq!(parsear_regla("s23/b3"), Some(CONWAY));
        assert!(parsear_regla("B9/S1").is_none());
        assert!(parsear_regla("B3").is_none());
        assert!(parsear_regla("xx").is_none());
    }

    #[test]
    fn blinker_periodo_2() {
        let t = toml::Table::new();
        let ctx = ComunCtx {
            cols: 10,
            filas: 10,
            semilla: 1,
            fps: 10,
        };
        let mut avisos = Vec::new();
        let _ = nuevo(&t, &ctx, &mut avisos);
        let mut v = Vida {
            cols: 10,
            filas: 10,
            semilla: 1,
            regla: CONWAY,
            densidad: 0.3,
            estela: 0,
            objetivo: 0.0,
            intervalo: 10,
            borrado: 0,
            viva: b'o',
            rastro: b"+".to_vec(),
            centro: false,
            celdas: vec![0; 100],
            sig: vec![0; 100],
            resto: vec![0; 100],
            bcols: 2,
            bhist: vec![BLOQUE_VACIO; 4 * PERIODOS],
            bhash: vec![BLOQUE_VACIO; 4],
            brepite: vec![0; 4],
            umbral_rep: 100,
            pausa: 10,
            desde_erosion: 0,
            erosiones: 0,
            generacion: 0,
            siembras: 0,
            borrados: 0,
            desde_siembra: 0,
            desde_borrado: 0,
            historia: [0; HISTORIA],
            ultimo: None,
        };
        for x in 3..6 {
            v.celdas[5 * 10 + x] = 1;
        }
        let ini = v.celdas.clone();
        v.paso();
        assert_ne!(v.celdas, ini);
        v.paso();
        assert_eq!(v.celdas, ini);
    }

    /// Un blinker aislado acaba perturbado; nunca hay borrado completo.
    #[test]
    fn oscilador_aislado_se_perturba() {
        let ctx = ComunCtx {
            cols: 40,
            filas: 24,
            semilla: 3,
            fps: 10,
        };
        let mut v = Vida {
            cols: 40,
            filas: 24,
            semilla: 3,
            regla: CONWAY,
            densidad: 0.3,
            estela: 0,
            objetivo: 0.0,
            intervalo: u64::MAX / 2,
            borrado: 0,
            viva: b'o',
            rastro: b"+".to_vec(),
            centro: false,
            celdas: vec![0; 960],
            sig: vec![0; 960],
            resto: vec![0; 960],
            bcols: 5,
            bhist: vec![BLOQUE_VACIO; 15 * PERIODOS],
            bhash: vec![BLOQUE_VACIO; 15],
            brepite: vec![0; 15],
            umbral_rep: (SEG_REPETIDO * ctx.fps as u64) as u32,
            pausa: SEG_PAUSA * ctx.fps as u64,
            desde_erosion: 0,
            erosiones: 0,
            generacion: 0,
            siembras: 0,
            borrados: 0,
            desde_siembra: 0,
            desde_borrado: 0,
            historia: [0; HISTORIA],
            ultimo: None,
        };
        for x in 10..13 {
            v.celdas[10 * 40 + x] = 1;
        }
        let mut perturbado = false;
        for _ in 0..(SEG_REPETIDO as usize + 10) * 10 {
            v.avanzar();
            if v.erosiones > 0 {
                perturbado = true;
                break;
            }
        }
        assert!(perturbado, "el blinker sigue idéntico para siempre");
        // La perturbación apaga el oscilador sin tocar el resto (no vacía todo
        // de golpe: el tablero ya estaba casi vacío, solo cambia el blinker).
        assert!(v.celdas.iter().filter(|&&c| c == 1).count() < 3);
    }

    /// Recorre muchos ticks: nunca un salto grande ni pantalla vacía mucho rato.
    #[test]
    fn nunca_se_reinicia() {
        for extra in [
            "",
            "reglas = \"B36/S23\"",
            "reglas = \"B3678/S34678\"\ndensidad_inicial = 0.45",
            "reglas = \"B357/S1358\"\ndensidad_inicial = 0.4",
            "reglas = \"B3/S12345\"\nsiembra = \"centro\"\ndensidad_inicial = 0.4\nborrado = 1.5",
        ] {
            let t: toml::Table = extra.parse().unwrap();
            let (cols, filas) = (120, 68);
            let ctx = ComunCtx {
                cols,
                filas,
                semilla: 5,
                fps: 10,
            };
            let mut g = nuevo(&t, &ctx, &mut Vec::new());
            let mut r = Rejilla::nueva(cols, filas);
            let n = r.celdas.len();
            let mut ant: Vec<Celda> = Vec::new();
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
            assert!(max_cambio <= 0.25, "{extra}: salto del {max_cambio}");
            assert!(max_vacio <= 30, "{extra}: {max_vacio} ticks vacía");
        }
    }
}
