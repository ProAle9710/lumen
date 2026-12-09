use super::{
    avisar_desconocidas, color, entero_rango, num_rango, pintar_circulo, rango2, rect_circulo,
    semilla_efectiva, Capa, Contexto, Rng,
};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;

/// Duración del fundido entre dos conjuntos de estrellas (s).
const FUNDIDO: f64 = 2.0;
/// Lado de las celdas de la rejilla espacial (px).
const CELDA: i32 = 64;
/// Holgura del rect sucio de cada estrella (borde antialias).
const MARGEN: f32 = 2.0;
/// Estrellas que titilan y cambian de valor en un mismo tick, como mucho
/// (por encima, el motor agrupa los rects y el área sucia se dispara).
const MAX_CAMBIOS_TICK: usize = 24;
const MAX_TURNOS: usize = 8;

struct Estrella {
    cx: f32,
    cy: f32,
    r: f32,
    base: f32,
    /// 0 = no titila.
    periodo: f64,
    fase: f64,
    /// Turno (0..pasos) en el que se renueva el brillo de una estrella que titila.
    turno: u32,
    rect: Rect,
}

/// Un conjunto de estrellas (una "generación") y lo último que se informó de él.
struct Conjunto {
    gen: u64,
    est: Vec<Estrella>,
    titilan: Vec<u32>,
    /// Opacidad (0–255) con la que está pintada cada estrella.
    q: Vec<u8>,
    ult_factor: Option<f32>,
    rejilla: Vec<Vec<u32>>,
    cols: i32,
    filas: i32,
}

/// Campo de estrellas fijas; una fracción titila y, opcionalmente, el conjunto
/// entero se reubica cada `reordenar_cada` s con un fundido de 2 s.
pub struct Estrellas {
    ancho: u32,
    alto: u32,
    escala_px: f32,
    cantidad: usize,
    tamano: (f64, f64),
    color: Color,
    brillo: (f64, f64),
    n_titilan: usize,
    /// El brillo de cada estrella que titila se muestrea cada `turnos` ticks, escalonadas.
    turnos: u32,
    periodo_titileo: (f64, f64),
    fps: u32,
    reordenar: f64,
    semilla: u64,
    conjuntos: Vec<Conjunto>,
}

impl Estrellas {
    pub fn nueva(
        def: &CapaDef,
        ctx: &Contexto,
        avisos: &mut Vec<String>,
    ) -> Result<Estrellas, String> {
        let p = &def.params;
        avisar_desconocidas(
            p,
            &[
                "cantidad",
                "tamano",
                "color",
                "brillo",
                "titilan",
                "periodo_titileo",
                "fps",
                "reordenar_cada",
                "semilla",
            ],
            avisos,
        );
        let cantidad = entero_rango(p, "cantidad", 400, 0, super::MAX_CANTIDAD, avisos) as usize;
        let tamano = rango2(p, "tamano", (0.6, 1.8), 0.05, 64.0, avisos);
        let col = color(
            p,
            "color",
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        )?;
        let brillo = rango2(p, "brillo", (0.25, 1.0), 0.0, 1.0, avisos);
        let titilan = num_rango(p, "titilan", 0.15, 0.0, 1.0, avisos);
        let periodo_titileo = rango2(p, "periodo_titileo", (2.0, 6.0), 0.1, 3600.0, avisos);
        let fps = entero_rango(p, "fps", 4, 1, 60, avisos) as u32;
        let mut reordenar = num_rango(p, "reordenar_cada", 300.0, 0.0, 1e7, avisos);
        if reordenar > 0.0 && reordenar < 3.0 {
            avisos.push(format!(
                "reordenar_cada = {reordenar} es menor que 3 s, se usa 3"
            ));
            reordenar = 3.0;
        }
        let semilla = entero_rango(p, "semilla", 0, 0, i64::MAX, avisos) as u64;
        let semilla = semilla_efectiva(if semilla != 0 { semilla } else { ctx.semilla });
        let n_titilan = (cantidad as f64 * titilan).round() as usize;
        Ok(Estrellas {
            ancho: ctx.ancho,
            alto: ctx.alto,
            escala_px: ctx.escala_px,
            cantidad,
            tamano,
            color: col,
            brillo,
            n_titilan,
            turnos: n_titilan.div_ceil(MAX_CAMBIOS_TICK).clamp(1, MAX_TURNOS) as u32,
            periodo_titileo,
            fps,
            reordenar,
            semilla,
            conjuntos: Vec::new(),
        })
    }

    fn generar(&self, gen: u64) -> Conjunto {
        let mut rng = Rng::new(self.semilla ^ gen.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let cols = (self.ancho as i32 + CELDA - 1) / CELDA;
        let filas = (self.alto as i32 + CELDA - 1) / CELDA;
        let mut c = Conjunto {
            gen,
            est: Vec::with_capacity(self.cantidad),
            titilan: Vec::new(),
            q: vec![0; self.cantidad],
            ult_factor: None,
            rejilla: vec![Vec::new(); (cols * filas).max(0) as usize],
            cols,
            filas,
        };
        for i in 0..self.cantidad {
            let cx = (rng.f64() * self.ancho as f64) as f32;
            let cy = (rng.f64() * self.alto as f64) as f32;
            let r = (rng.entre(self.tamano.0, self.tamano.1) * self.escala_px as f64) as f32;
            let base = rng.entre(self.brillo.0, self.brillo.1) as f32;
            let fase = rng.f64() * std::f64::consts::TAU;
            let periodo = rng.entre(self.periodo_titileo.0, self.periodo_titileo.1);
            let titila = i < self.n_titilan;
            let rect = rect_circulo(cx, cy, r, MARGEN);
            let x0 = (rect.x / CELDA).clamp(0, cols - 1);
            let x1 = ((rect.x + rect.w as i32) / CELDA).clamp(0, cols - 1);
            let y0 = (rect.y / CELDA).clamp(0, filas - 1);
            let y1 = ((rect.y + rect.h as i32) / CELDA).clamp(0, filas - 1);
            for fy in y0..=y1 {
                for fx in x0..=x1 {
                    c.rejilla[(fy * cols + fx) as usize].push(i as u32);
                }
            }
            let turno = if titila {
                c.titilan.len() as u32 % self.turnos
            } else {
                0
            };
            if titila {
                c.titilan.push(i as u32);
            }
            c.est.push(Estrella {
                cx,
                cy,
                r,
                base,
                periodo: if titila { periodo } else { 0.0 },
                fase,
                turno,
                rect,
            });
        }
        c
    }

    /// Índice del tick de la rejilla (múltiplos de 1/fps) vigente en `t`. Todo
    /// el estado de la capa es función de este índice: así los cambios solo
    /// ocurren en la rejilla y `proximo_cambio` es exacto.
    fn indice(&self, t: f64) -> i64 {
        (t.max(0.0) * self.fps as f64 + 1e-6).floor() as i64
    }

    fn generacion(&self, j: i64) -> u64 {
        if self.reordenar > 0.0 {
            let t = j as f64 / self.fps as f64;
            (t / self.reordenar + 1e-9).floor().max(0.0) as u64
        } else {
            0
        }
    }

    /// Generaciones visibles en el tick `j` con su factor de opacidad.
    fn necesarias(&self, j: i64) -> Vec<(u64, f32)> {
        let g = self.generacion(j);
        if g >= 1 {
            let t = j as f64 / self.fps as f64;
            let f = ((t - g as f64 * self.reordenar) / FUNDIDO).clamp(0.0, 1.0);
            if f < 1.0 {
                return vec![(g - 1, (1.0 - f) as f32), (g, f as f32)];
            }
        }
        vec![(g, 1.0)]
    }

    fn valor(&self, e: &Estrella, j: i64, factor: f32) -> u8 {
        let mut v = e.base * factor * (self.color.a as f32 / 255.0);
        if e.periodo > 0.0 {
            // Muestreo escalonado: el brillo se renueva una vez cada `turnos`
            // ticks (en el turno de la estrella) y se mantiene entre medias.
            let turnos = self.turnos as i64;
            let m = (j - e.turno as i64).div_euclid(turnos) * turnos + e.turno as i64;
            let ts = m as f64 / self.fps as f64;
            let s = 0.5 + 0.5 * (std::f64::consts::TAU * ts / e.periodo + e.fase).sin();
            v *= (0.35 + 0.65 * s) as f32;
        }
        (v * 255.0).round().clamp(0.0, 255.0) as u8
    }
}

impl Capa for Estrellas {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        let fps = self.fps as f64;
        let j = self.indice(t);
        let sig = (j + 1) as f64 / fps;
        if self.n_titilan > 0 || self.necesarias(j + 1) != self.necesarias(j) {
            return Some(sig);
        }
        if self.reordenar > 0.0 {
            // Quieta hasta el primer tick de la rejilla en la próxima reordenación.
            let g = self.generacion(j);
            let reorden = ((g + 1) as f64 * self.reordenar * fps - 1e-6).ceil() / fps;
            return Some(reorden.max(sig));
        }
        None
    }

    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>) {
        let j = self.indice(t);
        let necesarias = self.necesarias(j);
        // Conjuntos que ya no se ven: sus estrellas pintadas se borran.
        let mut i = 0;
        while i < self.conjuntos.len() {
            if necesarias.iter().any(|(g, _)| *g == self.conjuntos[i].gen) {
                i += 1;
            } else {
                let c = self.conjuntos.remove(i);
                for (e, q) in c.est.iter().zip(&c.q) {
                    if *q > 0 {
                        sucio.push(e.rect);
                    }
                }
            }
        }
        for (g, _) in &necesarias {
            if !self.conjuntos.iter().any(|c| c.gen == *g) {
                let c = self.generar(*g);
                self.conjuntos.push(c);
            }
        }
        self.conjuntos.sort_by_key(|c| c.gen);
        let mut conjuntos = std::mem::take(&mut self.conjuntos);
        for c in &mut conjuntos {
            let Some(&(_, factor)) = necesarias.iter().find(|(g, _)| *g == c.gen) else {
                continue;
            };
            let todas = c.ult_factor != Some(factor);
            c.ult_factor = Some(factor);
            let n = if todas { c.est.len() } else { c.titilan.len() };
            for k in 0..n {
                let i = if todas { k } else { c.titilan[k] as usize };
                let nq = self.valor(&c.est[i], j, factor);
                if nq != c.q[i] {
                    c.q[i] = nq;
                    sucio.push(c.est[i].rect);
                }
            }
        }
        self.conjuntos = conjuntos;
    }

    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        let mut cand: Vec<u32> = Vec::new();
        for c in &self.conjuntos {
            if c.cols == 0 || c.filas == 0 {
                continue;
            }
            let x0 = (recorte.x / CELDA).clamp(0, c.cols - 1);
            let x1 = ((recorte.x + recorte.w as i32) / CELDA).clamp(0, c.cols - 1);
            let y0 = (recorte.y / CELDA).clamp(0, c.filas - 1);
            let y1 = ((recorte.y + recorte.h as i32) / CELDA).clamp(0, c.filas - 1);
            cand.clear();
            for fy in y0..=y1 {
                for fx in x0..=x1 {
                    cand.extend_from_slice(&c.rejilla[(fy * c.cols + fx) as usize]);
                }
            }
            // Orden por índice: el mezclado es el mismo sea cual sea el recorte.
            cand.sort_unstable();
            cand.dedup();
            for &i in &cand {
                let i = i as usize;
                let q = c.q[i];
                let e = &c.est[i];
                if q == 0 || e.rect.interseca(recorte).is_none() {
                    continue;
                }
                pintar_circulo(
                    lienzo,
                    recorte,
                    e.cx,
                    e.cy,
                    e.r,
                    [self.color.r, self.color.g, self.color.b, q],
                );
            }
        }
    }

    fn fps(&self) -> u32 {
        self.fps
    }
}
