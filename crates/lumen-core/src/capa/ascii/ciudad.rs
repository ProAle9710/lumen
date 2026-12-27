//! Modo `ciudad`: ciudad costera de noche. Skyline de dos planos de edificios
//! (generados con la semilla) cuyas ventanas se encienden y apagan de una en
//! una con fundido, antenas con luz roja que late, luna, estrellas tenues,
//! agua en líneas con el reflejo tembloroso de la ciudad y un puente de
//! arcos por el que cruza un tren con las ventanas iluminadas. Función pura
//! del tick, sin estado.

use super::{
    bool_param, esc_diseno, hash, num_rango, ruido, suave, unitario, ComunCtx, Generador, Rejilla,
    VACIA,
};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "velocidad",
    "horizonte",
    "densidad",
    "tren",
    "periodo_tren",
    "estrellas",
    "luna",
];

/// Duración media (s) de cada tramo de una ventana y del fundido entre tramos.
const TRAMO: f64 = 240.0;
const FUNDIDO: f64 = 6.0;
/// Margen fuera de pantalla con el que entra y sale el tren (celdas).
const MARGEN: f64 = 6.0;
/// Rampa de caracteres para reflejos.
const RAMPA: &[u8] = b".:-=+";

struct Ventana {
    x: i32,
    y: i32,
    /// Brillo máximo, probabilidad de estar encendida, duración del tramo y
    /// desfase (para que no cambien todas a la vez).
    amp: f64,
    p: f64,
    per: f64,
    off: f64,
    id: i64,
}

struct Antena {
    x: i32,
    y: i32,
    fase: f64,
}

/// Rectángulo de un edificio (para repartir ventanas).
struct Bloque {
    id: u32,
    x0: i32,
    x1: i32,
    top: i32,
    p: f64,
    amp: f64,
}

struct Ciudad {
    fps: u32,
    vel: f64,
    semilla: u64,
    hy: i32,
    ywl: i32,
    yd: i32,
    luna_x: f64,
    luna: bool,
    tren: bool,
    /// Periodo efectivo entre trenes (s), duración del cruce, velocidad
    /// (celdas/s), longitud del tren y tamaño de vagón.
    periodo: f64,
    cruce: f64,
    vtren: f64,
    largo: i32,
    /// Lado en celdas de cada pieza del dibujo del tren.
    grosor: i32,
    vagon: i32,
    /// Estrellas: (x, y, tipo) con tipo 0 = ', 1 = ., 2 = titila.
    estrellas: Vec<(i32, i32, u8)>,
    luna_celdas: Vec<(i32, i32, u8, u8)>,
    base: Rejilla,
    ventanas: Vec<Ventana>,
    antenas: Vec<Antena>,
    puente: Rejilla,
    /// Capas temporales (reutilizadas entre ticks).
    ciudad: Rejilla,
    pte: Rejilla,
}

fn indice(cols: i32, filas: i32, x: i32, y: i32) -> Option<usize> {
    (x >= 0 && y >= 0 && x < cols && y < filas).then(|| (y * cols + x) as usize)
}

/// Pinta un bloque de edificio: cuerpo, tejado y arista izquierda.
#[allow(clippy::too_many_arguments)]
fn pintar(
    base: &mut Rejilla,
    dueno: &mut [u32],
    b: &Bloque,
    bajo: i32,
    cuerpo: (u8, u8),
    tejado: (u8, u8),
    arista: Option<(u8, u8)>,
) {
    for y in b.top..=bajo {
        for x in b.x0..=b.x1 {
            let (ch, lv) = if y == b.top {
                tejado
            } else if x == b.x0 && arista.is_some() {
                arista.unwrap_or(cuerpo)
            } else {
                cuerpo
            };
            base.set(x, y, ch, lv);
            if let Some(i) = indice(base.cols, base.filas, x, y) {
                dueno[i] = b.id;
            }
        }
    }
}

/// Luminosidad (0..1) de una ventana en el instante `tv`: cada tramo decide
/// si está encendida y entre tramos se funde despacio.
fn luz(v: &Ventana, sem: u64, tv: f64) -> f64 {
    let s = tv + v.off;
    let k = (s / v.per).floor();
    let fr = s - k * v.per;
    let k = k as i64;
    let on = |k: i64| -> f64 {
        let p = v.p.clamp(0.02, 0.97);
        f64::from(unitario(hash(sem ^ 0xA11, v.id, k, 0)) < p)
    };
    let cur = on(k);
    if fr < FUNDIDO {
        let prev = on(k - 1);
        prev + (cur - prev) * suave(fr / FUNDIDO)
    } else {
        cur
    }
}

/// Transforma una celda de la escena en su reflejo en el agua.
fn reflejo(c: (u8, u8), x: i32, r: i32, att: f64) -> Option<(u8, u8)> {
    let (_, lv) = c;
    if lv >= 4 {
        let l = ((f64::from(lv) * 0.85 * att).round() as u8).max(1);
        Some((RAMPA[usize::from(l - 1).min(RAMPA.len() - 1)], l))
    } else if lv == 3 {
        Some((b'-', 2))
    } else if (x + r) & 1 == 0 && lv > 0 {
        Some((b'.', 1))
    } else {
        None
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    Box::new(construir(p, ctx, avisos))
}

/// Lee los parámetros y construye toda la geometría estática.
fn construir(p: &toml::Table, ctx: &ComunCtx, avisos: &mut Vec<String>) -> Ciudad {
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 4.0, avisos);
    let hor = num_rango(p, "horizonte", 0.58, 0.4, 0.75, avisos);
    let dens = num_rango(p, "densidad", 0.6, 0.05, 0.95, avisos);
    let tren = bool_param(p, "tren", true, avisos);
    let per_cfg = num_rango(p, "periodo_tren", 40.0, 5.0, 600.0, avisos);
    let estrellas = bool_param(p, "estrellas", true, avisos);
    let luna = bool_param(p, "luna", true, avisos);
    let (cols, filas) = (ctx.cols, ctx.filas);
    let sem = ctx.semilla;
    let hy = ((hor * f64::from(filas)).round() as i32).clamp(1, (filas - 3).max(1));
    let hyf = f64::from(hy);

    // Edificios: plano de fondo (capa 0, más alto y tenue) y de frente.
    let mut base = Rejilla::nueva(cols, filas);
    let mut dueno = vec![0u32; (cols * filas) as usize];
    let mut bloques: Vec<Bloque> = Vec::new();
    let mut antenas = Vec::new();
    let mut id = 0u32;
    let bajo = hy - 1;
    for capa in 0..2i64 {
        let (hmin, hmax) = if capa == 0 {
            (0.22, 0.52)
        } else {
            (0.12, 0.40)
        };
        let (cuerpo, tejado, arista) = if capa == 0 {
            ((b'.', 1), (b'-', 2), None)
        } else {
            ((b':', 2), (b'=', 3), Some((b'|', 3)))
        };
        let mut x = -((hash(sem ^ 0xB0, capa, 0, 0) % 5) as i32);
        let mut n = 0i64;
        while x < cols {
            let h = |k: i64| unitario(hash(sem ^ 0xB1D, capa, n, k));
            let ancho = ((f64::from(cols) * (0.05 + 0.07 * h(0))).round() as i32).max(4)
                + if capa == 0 { 2 } else { 0 };
            let perfil = 0.55 + 0.45 * ruido(sem ^ 0x51, f64::from(x) * 0.045, capa as f64 * 7.0);
            let hf = (hmin + (hmax - hmin) * h(1).powf(1.3)) * perfil;
            let alto = ((hyf * hf).round() as i32).clamp(3, (hy - 1).max(3));
            let x1 = x + ancho - 1;
            let pb = (0.5 + h(6)).clamp(0.3, 1.5);
            let amp0 = if capa == 0 { 0.7 } else { 1.0 };
            id += 1;
            let mut top = (hy - alto).max(0);
            let b = Bloque {
                id,
                x0: x,
                x1,
                top,
                p: pb * dens,
                amp: amp0,
            };
            pintar(&mut base, &mut dueno, &b, bajo, cuerpo, tejado, arista);
            bloques.push(b);
            let xc = (x + x1) / 2;
            if h(2) < 0.3 && ancho >= 8 && alto >= 8 {
                let t2 = (top - ((hyf * 0.07).round() as i32).max(2)).max(0);
                id += 1;
                let b2 = Bloque {
                    id,
                    x0: x + 2,
                    x1: x1 - 2,
                    top: t2,
                    p: pb * dens,
                    amp: amp0,
                };
                pintar(&mut base, &mut dueno, &b2, bajo, cuerpo, tejado, arista);
                bloques.push(b2);
                top = t2;
            }
            if hf > 0.28 && h(3) < 0.55 && top > 0 {
                let largo = 3 + (h(4) * 3.0) as i32;
                for y in (top - largo)..top {
                    base.set(xc, y, b'|', 3);
                }
                if top - largo >= 0 {
                    antenas.push(Antena {
                        x: xc,
                        y: top - largo,
                        fase: h(7) * TAU,
                    });
                }
            }
            x = x1 + 1;
            n += 1;
        }
    }
    // Muelle con farolas.
    for x in 0..cols {
        let lamp = (x + (hash(sem ^ 0x1A, 0, 0, 0) % 11) as i32) % 11 == 0;
        base.set(
            x,
            hy,
            if lamp { b'+' } else { b'=' },
            if lamp { 4 } else { 2 },
        );
    }
    // Quita antenas tapadas por edificios del plano delantero.
    antenas.retain(|a| indice(cols, filas, a.x, a.y).is_some_and(|i| base.celdas[i] == (b'|', 3)));

    // Ventanas en rejilla 2x2 sobre los cuerpos visibles.
    let mut ventanas = Vec::new();
    let mut wid = 0i64;
    for b in &bloques {
        let mut y = b.top + 2;
        while y <= hy - 3 {
            let mut x = b.x0 + 1;
            while x < b.x1 {
                if indice(cols, filas, x, y).is_some_and(|i| dueno[i] == b.id) {
                    let h = |k: i64| unitario(hash(sem ^ 0xC0DE, wid, k, 1));
                    ventanas.push(Ventana {
                        x,
                        y,
                        amp: b.amp * (0.6 + 0.4 * h(0)),
                        p: b.p,
                        per: TRAMO * (0.6 + 0.8 * h(1)),
                        off: h(2) * TRAMO * 1.4,
                        id: wid,
                    });
                }
                wid += 1;
                x += 2;
            }
            y += 2;
        }
    }

    // Estrellas y luna.
    let mut est = Vec::new();
    if estrellas {
        for fy in 0..(hy - 1).max(0).min(filas) {
            for fx in 0..cols {
                let rr = unitario(hash(sem ^ 0x57, i64::from(fx), i64::from(fy), 0));
                if rr < 0.005 {
                    est.push((fx, fy, 2));
                } else if rr < 0.009 {
                    est.push((fx, fy, 1));
                } else if rr < 0.014 {
                    est.push((fx, fy, 0));
                }
            }
        }
    }
    let luna_x = (f64::from(cols) * 0.78).floor() + 0.5;
    let mut luna_celdas = Vec::new();
    if luna {
        let (cy, r) = (hyf * 0.2, (0.075 * f64::from(filas)).max(1.5));
        for fy in (cy - r - 1.0) as i32..=(cy + r + 1.0) as i32 {
            for fx in (luna_x - r - 1.0) as i32..=(luna_x + r + 1.0) as i32 {
                let (dx, dy) = (f64::from(fx) + 0.5 - luna_x, f64::from(fy) + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d > r {
                    continue;
                }
                // Creciente: la sombra es un disco desplazado.
                let (sx, sy) = (dx - 0.5 * r, dy + 0.15 * r);
                if (sx * sx + sy * sy).sqrt() < 0.95 * r {
                    luna_celdas.push((fx, fy, b'.', 1));
                } else {
                    let (ch, lv) = if d > r * 0.8 { (b'#', 6) } else { (b'@', 7) };
                    luna_celdas.push((fx, fy, ch, lv));
                }
            }
        }
    }

    // Puente de arcos sobre el agua.
    let agua = f64::from((filas - hy - 1).max(1));
    let yd = (hy + 1 + (0.25 * agua).round() as i32).min((filas - 4).max(hy + 1));
    let ywl = yd + 2 + ((0.18 * agua).round() as i32).max(2);
    let mut puente = Rejilla::nueva(cols, filas);
    let tramos: i32 = if cols >= 60 {
        3
    } else if cols >= 30 {
        2
    } else {
        1
    };
    let pilar = |i: i32| ((i * (cols - 1)) as f64 / f64::from(tramos)).round() as i32;
    let ha = f64::from(
        ((0.15 * f64::from(filas)).round() as i32)
            .max(4)
            .min((yd - 1).max(1)),
    );
    for i in 0..tramos {
        let (x0, x1) = (pilar(i), pilar(i + 1));
        let span = f64::from((x1 - x0).max(1));
        let yarco = |xf: f64| f64::from(yd) - ha * 4.0 * (xf / span) * (1.0 - xf / span);
        for x in x0..=x1 {
            let xf = f64::from(x - x0);
            if (x - x0) % 3 == 1 {
                for y in (yarco(xf).round() as i32 + 1)..yd {
                    puente.set(x, y, b'|', 2);
                }
            }
        }
        for x in x0..=x1 {
            let xf = f64::from(x - x0);
            let (ya, yb) = (yarco(xf - 0.5), yarco(xf + 0.5));
            let ch = if (yb - ya).abs() < 0.5 {
                b'_'
            } else if yb < ya {
                b'/'
            } else {
                b'\\'
            };
            for y in (ya.min(yb).round() as i32)..=(ya.max(yb).round() as i32) {
                puente.set(x, y, ch, 5);
            }
        }
    }
    for x in 0..cols {
        puente.set(x, yd, b'=', 5);
        puente.set(x, yd + 1, if x % 2 == 0 { b'/' } else { b'\\' }, 3);
        puente.set(x, yd + 2, b'=', 4);
    }
    for i in 0..=tramos {
        let px = pilar(i).clamp(1, (cols - 2).max(1));
        for y in (yd + 3)..=ywl {
            puente.set(px - 1, y, b'|', 3);
            puente.set(px, y, b'|', 3);
        }
    }

    // Tren: vagones de 3m+1 columnas de `grosor` celdas; el periodo efectivo nunca es menor que
    // el cruce (así no se corta a mitad).
    let m = (cols / 36).clamp(2, 3);
    let vagon = 3 * m + 1;
    let grosor = esc_diseno(filas).round() as i32;
    let ncoches = (cols / 24).clamp(2, 5);
    let largo = ncoches * (vagon + 1) - 1;
    let vtren = (0.085 * f64::from(cols)).max(3.0);
    let cruce = (f64::from(cols + largo * grosor) + 2.0 * MARGEN * f64::from(grosor)) / vtren;
    let periodo = if per_cfg < cruce + 3.0 {
        avisos.push(format!(
            "periodo_tren: {per_cfg} es menor que el cruce del tren, se usa {:.0}",
            cruce + 3.0
        ));
        cruce + 3.0
    } else {
        per_cfg
    };

    Ciudad {
        fps: ctx.fps.max(1),
        vel,
        semilla: sem,
        hy,
        ywl,
        yd,
        luna_x,
        luna,
        tren,
        periodo,
        cruce,
        vtren,
        largo,
        grosor,
        vagon,
        estrellas: est,
        luna_celdas,
        ciudad: Rejilla::nueva(cols, filas),
        pte: Rejilla::nueva(cols, filas),
        base,
        ventanas,
        antenas,
        puente,
    }
}

impl Ciudad {
    /// Posición del frente del tren y sentido (+1 hacia la derecha) en `tv`.
    fn tren_pos(&self, tv: f64) -> Option<(f64, i32)> {
        if !self.tren {
            return None;
        }
        // El primer tren sale poco después del inicio.
        let tt = tv + 0.85 * self.periodo;
        let k = (tt / self.periodo).floor();
        let fase = tt - k * self.periodo;
        if fase >= self.cruce {
            return None;
        }
        let dir = if hash(self.semilla ^ 0x7A1, k as i64, 0, 0) & 1 == 0 {
            1
        } else {
            -1
        };
        let cols = f64::from(self.pte.cols);
        let margen = MARGEN * f64::from(self.grosor);
        let xf = if dir == 1 {
            -margen + self.vtren * fase
        } else {
            cols - 1.0 + margen - self.vtren * fase
        };
        Some((xf, dir))
    }

    /// Dibuja el tren en `self.pte` (que ya contiene el puente).
    fn dibujar_tren(&mut self, tv: f64) {
        let Some((xf, dir)) = self.tren_pos(tv) else {
            return;
        };
        let xf = xf.round() as i32;
        let (yd, vagon, k) = (self.yd, self.vagon, self.grosor);
        let pte = &mut self.pte;
        // Pieza `u` (hacia atrás desde el frente) de la fila `alto` sobre la vía.
        let mut poner = |u: i32, alto: i32, ch: u8, lv: u8| {
            for i in 0..k * k {
                let (dx, dy) = (i % k, i / k);
                pte.set(
                    xf - dir * (u * k + dx),
                    yd - 1 - (alto - 1) * k - dy,
                    ch,
                    lv,
                );
            }
        };
        // Luz del faro delantero sobre la vía.
        for (n, (ch, lv)) in [(b':', 5), (b'.', 3), (b'.', 2)].into_iter().enumerate() {
            poner(-(n as i32 + 1), 2, ch, lv);
        }
        for u in 0..self.largo {
            let (coche, w) = (u / (vagon + 1), u % (vagon + 1));
            if w == vagon {
                poner(u, 2, b'-', 3);
                continue;
            }
            let loco = coche == 0;
            // Ruedas, faldón, ventanas y techo.
            if matches!(w, 1 | 2) || matches!(vagon - w, 2 | 3) {
                poner(u, 1, b'o', 4);
            }
            poner(u, 2, b'=', 4);
            let ventana = if loco {
                w < 3
            } else {
                w % 3 != 0 && w != 0 && w != vagon - 1
            };
            let (ch, lv) = if ventana {
                (b'#', 7)
            } else if loco {
                (b'#', 3)
            } else {
                (b'|', 4)
            };
            poner(u, 3, ch, lv);
            poner(u, 4, b'_', 4);
            if loco && u == 0 {
                poner(u, 2, b'@', 8);
            }
        }
    }
}

impl Generador for Ciudad {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let tv = j as f64 / f64::from(self.fps) * self.vel;
        let (cols, filas) = (rej.cols, rej.filas);
        rej.limpiar();

        // Cielo: estrellas (algunas titilan) y luna.
        let tl = tv * 0.6;
        let (paso, fr) = (tl.floor() as i64, suave(tl - tl.floor()));
        for &(fx, fy, tipo) in &self.estrellas {
            match tipo {
                2 => {
                    let h = |k: i64| {
                        unitario(hash(self.semilla, i64::from(fx), i64::from(fy), paso + k))
                    };
                    let g = h(0) + (h(1) - h(0)) * fr;
                    rej.set(fx, fy, b'.', 1 + (g * 2.99) as u8);
                }
                1 => rej.set(fx, fy, b'.', 1),
                _ => rej.set(fx, fy, b'\'', 1),
            }
        }
        for &(fx, fy, ch, lv) in &self.luna_celdas {
            rej.set(fx, fy, ch, lv);
        }

        // Ciudad: edificios + ventanas con fundido + luces de antena.
        self.ciudad.celdas.copy_from_slice(&self.base.celdas);
        for v in &self.ventanas {
            let l = luz(v, self.semilla, tv) * v.amp;
            if l >= 0.08 {
                let idx = ((l * 5.99) as usize).min(5);
                let ch = b"-=+##@"[idx];
                self.ciudad.set(v.x, v.y, ch, 2 + (l * 5.5).round() as u8);
            }
        }
        for a in &self.antenas {
            let s = (0.5 + 0.5 * (tv * 1.6 + a.fase).sin()).powi(2);
            let lv = 1 + (s * 6.0).round() as u8;
            self.ciudad
                .set(a.x, a.y, if lv >= 4 { b'*' } else { b'.' }, lv);
        }

        // Puente y tren.
        self.pte.celdas.copy_from_slice(&self.puente.celdas);
        self.dibujar_tren(tv);

        // Agua: líneas, reflejos temblorosos y estela de la luna.
        let (hy, ywl) = (self.hy, self.ywl);
        let agua = f64::from((filas - hy - 1).max(1));
        for r in (hy + 1)..filas {
            let cerca = f64::from(r - hy) / agua;
            let att = 1.0 - 0.55 * cerca;
            let amp = 0.5 + 1.1 * cerca;
            let dx = (amp * (0.9 * f64::from(r) + 0.7 * tv).sin()).round() as i32;
            let rf = f64::from(r);
            let hw = 1.0 + 0.12 * f64::from(r - hy);
            for x in 0..cols {
                let xf = f64::from(x);
                let v = (xf * 0.33 + tv * 0.9 + rf * 2.1).sin()
                    * (xf * 0.12 - tv * 0.4 + rf * 0.9).sin();
                let mut celda = VACIA;
                if v > 0.5 {
                    celda = (b'~', 1 + (cerca * 2.2) as u8);
                } else if v > 0.25 {
                    celda = (b'-', 1);
                }
                let sx = (x + dx).clamp(0, cols - 1);
                if v <= 0.7 {
                    let sr = 2 * hy + 1 - r;
                    if sr >= 0 {
                        let c = self.ciudad.celdas[(sr * cols + sx) as usize];
                        if let Some(c) = reflejo(c, x, r, att) {
                            celda = c;
                        }
                    }
                    if r > ywl {
                        let sr = 2 * ywl - r;
                        if sr >= 0 {
                            let c = self.pte.celdas[(sr * cols + sx) as usize];
                            if let Some(c) = reflejo(c, x, r, att * 0.8) {
                                celda = c;
                            }
                        }
                    }
                }
                if self.luna && (xf + 0.5 - self.luna_x).abs() <= hw && celda.1 <= 2 {
                    let w = (xf * 1.7 + rf * 2.9 + tv * 1.3).sin();
                    if w > 0.1 {
                        celda = (b'-', if w > 0.6 { 4 } else { 3 });
                    }
                }
                if celda != VACIA {
                    rej.set(x, r, celda.0, celda.1);
                }
            }
        }

        // La ciudad y el puente tapan lo que tienen detrás.
        for (d, &c) in rej.celdas.iter_mut().zip(&self.ciudad.celdas) {
            if c != VACIA {
                *d = c;
            }
        }
        for (d, &c) in rej.celdas.iter_mut().zip(&self.pte.celdas) {
            if c != VACIA {
                *d = c;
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

    fn ctx() -> ComunCtx {
        ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        }
    }

    fn gen() -> Box<dyn Generador> {
        nuevo(&toml::Table::new(), &ctx(), &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen(), gen());
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 300] {
            a.calcular(j, &mut ra);
        }
        b.calcular(300, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(
            vis > 500 && vis < ra.celdas.len() * 3 / 4,
            "visibles: {vis}"
        );
        assert_eq!(ra.celdas[0].1, 0);
    }

    #[test]
    fn sin_saltos_entre_ticks() {
        let mut g = gen();
        let (mut a, mut b) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        let mut max = 0;
        for j in (0..8000).step_by(17) {
            g.calcular(j, &mut a);
            g.calcular(j + 1, &mut b);
            let cambian = a
                .celdas
                .iter()
                .zip(&b.celdas)
                .filter(|(x, y)| x != y)
                .count();
            max = max.max(cambian);
            assert!(cambian < a.celdas.len() / 8, "j={j}: cambian {cambian}");
        }
        eprintln!("ciudad: máximo de celdas que cambian por tick: {max}");
    }

    #[test]
    fn ventanas_cambian_de_una_en_una() {
        let c = construir(&toml::Table::new(), &ctx(), &mut Vec::new());
        assert!(c.ventanas.len() > 100, "ventanas: {}", c.ventanas.len());
        let dt = 1.0 / 15.0;
        let n = c.ventanas.len();
        for j in (0..20000).step_by(61) {
            let (t0, t1) = (j as f64 * dt, (j + 1) as f64 * dt);
            let mut moviendo = 0;
            for v in &c.ventanas {
                let d = (luz(v, c.semilla, t1) - luz(v, c.semilla, t0)).abs();
                assert!(d < 0.12, "salto de ventana {d}");
                if d > 0.0 {
                    moviendo += 1;
                }
            }
            assert!(
                moviendo * 10 < n,
                "j={j}: {moviendo} de {n} ventanas a la vez"
            );
        }
    }

    #[test]
    fn tren_entra_y_sale_sin_saltos() {
        let mut c = construir(&toml::Table::new(), &ctx(), &mut Vec::new());
        let mut ant = c.puente.celdas.clone();
        let (mut visto, mut maxd) = (false, 0);
        for j in 0..3000 {
            c.pte.celdas.copy_from_slice(&c.puente.celdas);
            c.dibujar_tren(j as f64 / 15.0);
            let d = c
                .pte
                .celdas
                .iter()
                .zip(&c.puente.celdas)
                .filter(|(a, b)| a != b)
                .count();
            visto |= d > 20;
            let cambio = c
                .pte
                .celdas
                .iter()
                .zip(&ant)
                .filter(|(a, b)| a != b)
                .count();
            maxd = maxd.max(cambio);
            ant.clone_from(&c.pte.celdas);
            if j == 0 {
                assert_eq!(d, 0, "el tren no debe verse en el primer tick");
            }
        }
        assert!(visto, "el tren debe cruzar");
        assert!(maxd <= 130, "cambio brusco del tren: {maxd}");
    }

    #[test]
    fn parametros_invalidos_avisan() {
        for src in [
            "horizonte = 9.0",
            "densidad = \"x\"",
            "periodo_tren = -1",
            "periodo_tren = 6",
            "tren = 3",
            "velocidad = 99.0",
            "estrellas = \"si\"",
            "luna = 1",
        ] {
            let p: toml::Table = src.parse().unwrap();
            let mut av = Vec::new();
            nuevo(&p, &ctx(), &mut av);
            assert!(!av.is_empty(), "sin aviso para: {src}");
        }
        let mut av = Vec::new();
        nuevo(&toml::Table::new(), &ctx(), &mut av);
        assert!(av.is_empty(), "avisos con parámetros por defecto: {av:?}");
    }

    #[test]
    fn sin_panico_en_limites() {
        for (c, f) in [(1, 1), (400, 225), (7, 300), (3, 5), (60, 4)] {
            let ctx = ComunCtx {
                cols: c,
                filas: f,
                semilla: 1,
                fps: 60,
            };
            for src in [
                "",
                "velocidad = 4.0\nhorizonte = 0.75\ndensidad = 0.95\nperiodo_tren = 5.0",
                "velocidad = 0.0\nhorizonte = 0.4\ntren = false\nestrellas = false\nluna = false",
            ] {
                let p: toml::Table = src.parse().unwrap();
                let mut g = nuevo(&p, &ctx, &mut Vec::new());
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 600, 1_000_000_000] {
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
            g.calcular(j * 7, &mut r);
        }
        eprintln!("ciudad: {:?} por tick", t0.elapsed() / 300);
    }
}
