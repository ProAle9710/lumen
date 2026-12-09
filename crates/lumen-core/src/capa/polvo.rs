use super::{
    avisar_desconocidas, color, entero_rango, num_rango, pintar_circulo, rango2, rect_circulo,
    semilla_efectiva, Capa, Contexto, Rng,
};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;

/// Holgura del rect sucio de cada partícula (borde antialias).
const MARGEN: f32 = 2.0;
/// Partículas que se mueven en un mismo tick, como mucho (por encima, el motor
/// agrupa los rects y el área sucia se dispara).
const MAX_CAMBIOS_TICK: usize = 24;
const MAX_TURNOS: usize = 8;

struct Particula {
    /// Posición inicial en el dominio envolvente (px).
    x0: f64,
    y0: f64,
    vx: f64,
    vy: f64,
    r: f32,
    alfa: u8,
    /// Turno (0..turnos) en el que la partícula avanza.
    turno: u32,
    /// Posición cuantizada (px enteros) y rect de lo último informado.
    pos: Option<(i32, i32)>,
}

/// Partículas que derivan en línea recta y reaparecen por el borde opuesto.
pub struct Polvo {
    ancho: f64,
    alto: f64,
    /// Margen fuera de pantalla del dominio envolvente: las partículas saltan
    /// de un lado al otro sin verse a medias.
    margen: f64,
    color: Color,
    fps: u32,
    turnos: u32,
    parts: Vec<Particula>,
}

impl Polvo {
    pub fn nueva(def: &CapaDef, ctx: &Contexto, avisos: &mut Vec<String>) -> Result<Polvo, String> {
        let p = &def.params;
        avisar_desconocidas(
            p,
            &[
                "cantidad",
                "tamano",
                "color",
                "brillo",
                "deriva",
                "direccion",
                "fps",
            ],
            avisos,
        );
        let cantidad = entero_rango(p, "cantidad", 150, 0, super::MAX_CANTIDAD, avisos) as usize;
        let tamano = rango2(p, "tamano", (0.5, 1.5), 0.05, 64.0, avisos);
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
        let brillo = rango2(p, "brillo", (0.2, 0.8), 0.0, 1.0, avisos);
        let deriva = rango2(p, "deriva", (0.002, 0.008), 0.0, 10.0, avisos);
        let direccion = num_rango(p, "direccion", 200.0, -3600.0, 3600.0, avisos);
        let fps = entero_rango(p, "fps", 6, 1, 60, avisos) as u32;

        let (ancho, alto) = (ctx.ancho as f64, ctx.alto as f64);
        let margen = (tamano.1 * ctx.escala_px as f64).ceil() + MARGEN as f64 + 1.0;
        let (dw, dh) = (ancho + 2.0 * margen, alto + 2.0 * margen);
        let (dx, dy) = (direccion.to_radians().cos(), direccion.to_radians().sin());
        let mut rng = Rng::new(semilla_efectiva(ctx.semilla) ^ 0x901B0);
        let turnos = cantidad.div_ceil(MAX_CAMBIOS_TICK).clamp(1, MAX_TURNOS) as u32;
        let parts = (0..cantidad)
            .map(|i| {
                // La velocidad es fracción de pantalla (del ancho) por segundo.
                let v = rng.entre(deriva.0, deriva.1) * ancho;
                Particula {
                    x0: rng.f64() * dw,
                    y0: rng.f64() * dh,
                    vx: v * dx,
                    vy: v * dy,
                    r: (rng.entre(tamano.0, tamano.1) * ctx.escala_px as f64) as f32,
                    alfa: (rng.entre(brillo.0, brillo.1) * (col.a as f64 / 255.0) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                    turno: i as u32 % turnos,
                    pos: None,
                }
            })
            .collect();
        Ok(Polvo {
            ancho,
            alto,
            margen,
            color: col,
            fps,
            turnos,
            parts,
        })
    }

    /// Índice del tick de la rejilla (múltiplos de 1/fps) vigente en `t`.
    fn indice(&self, t: f64) -> i64 {
        (t.max(0.0) * self.fps as f64 + 1e-6).floor() as i64
    }

    /// Posición cuantizada (px enteros de pantalla) de la partícula en `t`.
    /// Cada partícula se mueve solo en su turno (cada `turnos` ticks) y se
    /// queda quieta entre medias; es función pura de `t`.
    fn posicion(&self, p: &Particula, t: f64) -> (i32, i32) {
        let turnos = self.turnos as i64;
        let m = (self.indice(t) - p.turno as i64).div_euclid(turnos) * turnos + p.turno as i64;
        let t = m as f64 / self.fps as f64;
        let (dw, dh) = (
            self.ancho + 2.0 * self.margen,
            self.alto + 2.0 * self.margen,
        );
        let x = (p.x0 + p.vx * t).rem_euclid(dw) - self.margen;
        let y = (p.y0 + p.vy * t).rem_euclid(dh) - self.margen;
        (x.round() as i32, y.round() as i32)
    }
}

impl Capa for Polvo {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        // Los cambios caen en la rejilla de ticks (múltiplos de 1/fps).
        let moviendose = self
            .parts
            .iter()
            .any(|p| p.alfa > 0 && (p.vx != 0.0 || p.vy != 0.0));
        moviendose.then(|| (self.indice(t) + 1) as f64 / self.fps as f64)
    }

    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>) {
        let t = t.max(0.0);
        let mut partes = std::mem::take(&mut self.parts);
        for p in &mut partes {
            let nueva = self.posicion(p, t);
            if p.pos == Some(nueva) || p.alfa == 0 {
                continue;
            }
            // Posición vieja y nueva por separado: si salta por el borde, no
            // se pide el rect que las une.
            if let Some((x, y)) = p.pos {
                sucio.push(rect_circulo(x as f32, y as f32, p.r, MARGEN));
            }
            sucio.push(rect_circulo(nueva.0 as f32, nueva.1 as f32, p.r, MARGEN));
            p.pos = Some(nueva);
        }
        self.parts = partes;
    }

    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        for p in &self.parts {
            let Some((x, y)) = p.pos else { continue };
            let (cx, cy) = (x as f32, y as f32);
            if p.alfa == 0
                || rect_circulo(cx, cy, p.r, MARGEN)
                    .interseca(recorte)
                    .is_none()
            {
                continue;
            }
            pintar_circulo(
                lienzo,
                recorte,
                cx,
                cy,
                p.r,
                [self.color.r, self.color.g, self.color.b, p.alfa],
            );
        }
    }

    fn fps(&self) -> u32 {
        self.fps
    }
}
