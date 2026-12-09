use super::{
    avisar_desconocidas, color, entero_rango, num_rango, rango2, semilla_efectiva, Capa, Contexto,
    Rng,
};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;
use std::f64::consts::TAU;

/// Separación horizontal entre puntos de la polilínea (px).
const PASO_X: f64 = 3.0;
/// Holgura de la banda sucia (px), además de amplitud y halo.
const MARGEN: f64 = 2.0;
const MAX_LINEAS: usize = 8;

struct Seno {
    /// Longitud de onda (px).
    longitud: f64,
    peso: f64,
    fase: f64,
    /// +1 / -1: sentido en que viaja.
    sentido: f64,
}

struct Linea {
    color: Color,
    /// Grosor del trazo (px del lienzo).
    grosor: f32,
    senos: Vec<Seno>,
}

/// Líneas onduladas (suma de 2–3 senos) con un halo barato: el mismo trazo,
/// 4 veces más grueso y con opacidad `brillo_halo`.
pub struct Onda {
    ancho: u32,
    y: f64,
    amplitud: f64,
    velocidad: f64,
    brillo_halo: f64,
    fps: u32,
    lineas: Vec<Linea>,
    banda: Rect,
    /// Trazos de la última `actualizar` (coordenadas de pantalla).
    caminos: Vec<tiny_skia::Path>,
    t: Option<f64>,
    /// Banda rasterizada en la última `actualizar`.
    sprite: Option<tiny_skia::Pixmap>,
}

fn lineas_defecto() -> Vec<(Color, f64)> {
    vec![
        (
            Color {
                r: 0x22,
                g: 0xd3,
                b: 0xee,
                a: 255,
            },
            1.5,
        ),
        (
            Color {
                r: 0xa8,
                g: 0x55,
                b: 0xf7,
                a: 255,
            },
            1.2,
        ),
    ]
}

fn leer_lineas(p: &toml::Table, avisos: &mut Vec<String>) -> Result<Vec<(Color, f64)>, String> {
    let Some(v) = p.get("lineas") else {
        return Ok(lineas_defecto());
    };
    let arr = v
        .as_array()
        .ok_or("lineas: se esperaba una lista de { color, grosor }")?;
    if arr.len() > MAX_LINEAS {
        avisos.push(format!(
            "lineas: más de {MAX_LINEAS}, se ignoran las sobrantes"
        ));
    }
    let mut out = Vec::new();
    for (i, item) in arr.iter().take(MAX_LINEAS).enumerate() {
        let t = item
            .as_table()
            .ok_or_else(|| format!("lineas[{i}]: se esperaba {{ color, grosor }}"))?;
        avisar_desconocidas(t, &["color", "grosor"], avisos);
        let c =
            color(t, "color", lineas_defecto()[0].0).map_err(|e| format!("lineas[{i}]: {e}"))?;
        let g = num_rango(t, "grosor", 1.5, 0.1, 100.0, avisos);
        out.push((c, g));
    }
    Ok(out)
}

impl Onda {
    pub fn nueva(def: &CapaDef, ctx: &Contexto, avisos: &mut Vec<String>) -> Result<Onda, String> {
        let p = &def.params;
        avisar_desconocidas(
            p,
            &[
                "lineas",
                "y",
                "amplitud",
                "longitud",
                "velocidad",
                "brillo_halo",
                "fps",
            ],
            avisos,
        );
        let defs = leer_lineas(p, avisos)?;
        let y = num_rango(p, "y", 0.83, -1.0, 2.0, avisos);
        let amplitud = num_rango(p, "amplitud", 0.02, 0.0, 1.0, avisos);
        let longitud = rango2(p, "longitud", (0.6, 1.4), 0.02, 20.0, avisos);
        let velocidad = num_rango(p, "velocidad", 0.03, -100.0, 100.0, avisos);
        let brillo_halo = num_rango(p, "brillo_halo", 0.35, 0.0, 1.0, avisos);
        let fps = entero_rango(p, "fps", 10, 1, 60, avisos) as u32;

        let mut rng = Rng::new(semilla_efectiva(ctx.semilla) ^ 0x0DA0);
        let lineas: Vec<Linea> = defs
            .into_iter()
            .map(|(color, grosor)| {
                let n = 2 + (rng.sig() % 2) as usize;
                let mut senos: Vec<Seno> = (0..n)
                    .map(|_| Seno {
                        longitud: rng.entre(longitud.0, longitud.1) * ctx.ancho as f64,
                        peso: rng.entre(0.5, 1.0),
                        fase: rng.f64() * TAU,
                        sentido: if rng.sig() & 1 == 0 { 1.0 } else { -1.0 },
                    })
                    .collect();
                let suma: f64 = senos.iter().map(|s| s.peso).sum();
                for s in &mut senos {
                    s.peso /= suma;
                }
                Linea {
                    color,
                    grosor: (grosor * ctx.escala_px as f64) as f32,
                    senos,
                }
            })
            .collect();

        let amp_px = amplitud * ctx.alto as f64;
        let grosor_max = lineas.iter().map(|l| l.grosor).fold(0.0f32, f32::max) as f64;
        let mitad = amp_px + grosor_max * 4.0 / 2.0 + MARGEN;
        let centro = y * ctx.alto as f64;
        let y0 = (centro - mitad).floor();
        let y1 = (centro + mitad).ceil();
        let banda = Rect {
            x: 0,
            y: y0.clamp(-1e9, 1e9) as i32,
            w: ctx.ancho.max(1),
            h: (y1 - y0).clamp(0.0, 1e9) as u32,
        };
        let ancho = ctx.ancho.max(1);
        Ok(Onda {
            ancho,
            y: centro,
            amplitud: amp_px,
            velocidad,
            brillo_halo,
            fps,
            lineas,
            banda,
            caminos: Vec::new(),
            t: None,
            sprite: tiny_skia::Pixmap::new(ancho.max(1), banda.h.max(1)),
        })
    }

    /// Rasteriza las líneas en el sprite de la banda. Lo dibujado depende del
    /// `t` exacto con el que se llame a `actualizar` (el motor lo programa en
    /// la rejilla de ticks); el sprite se rehace en cada actualización.
    fn rasterizar(&mut self) {
        let Some(sprite) = self.sprite.as_mut() else {
            return;
        };
        sprite.fill(tiny_skia::Color::TRANSPARENT);
        let tr = tiny_skia::Transform::from_translate(-self.banda.x as f32, -self.banda.y as f32);
        for (l, camino) in self.lineas.iter().zip(&self.caminos) {
            let alfa = l.color.a as f64 / 255.0;
            for (ancho, opacidad) in [(l.grosor * 4.0, self.brillo_halo * alfa), (l.grosor, alfa)] {
                let a = (opacidad * 255.0).round().clamp(0.0, 255.0) as u8;
                if a == 0 {
                    continue;
                }
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(l.color.r, l.color.g, l.color.b, a);
                paint.anti_alias = true;
                let stroke = tiny_skia::Stroke {
                    width: ancho,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Default::default()
                };
                sprite.stroke_path(camino, &paint, &stroke, tr, None);
            }
        }
    }

    fn construir_caminos(&mut self, t: f64) {
        self.caminos.clear();
        let n = (self.ancho as f64 / PASO_X).ceil() as usize + 3;
        for l in &self.lineas {
            let mut pb = tiny_skia::PathBuilder::new();
            for k in 0..n {
                let x = -PASO_X + k as f64 * PASO_X;
                let s: f64 = l
                    .senos
                    .iter()
                    .map(|s| {
                        s.peso
                            * (TAU * (x / s.longitud - s.sentido * self.velocidad * t) + s.fase)
                                .sin()
                    })
                    .sum();
                let (px, py) = (x as f32, (self.y + self.amplitud * s) as f32);
                if k == 0 {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            if let Some(path) = pb.finish() {
                self.caminos.push(path);
            }
        }
    }
}

impl Capa for Onda {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        // Cambia de forma continua: siempre hay un cambio pendiente (el motor
        // limita el ritmo a `fps`).
        (self.velocidad != 0.0).then_some(t)
    }

    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>) {
        let t = t.max(0.0);
        if self.t == Some(t) || self.lineas.is_empty() {
            self.t = Some(t);
            return;
        }
        // La forma cambia con t: se recalcula el trazo una vez por tick y se
        // repinta la banda completa.
        let primera = self.t.is_none();
        self.t = Some(t);
        if primera || self.velocidad != 0.0 {
            self.construir_caminos(t);
            self.rasterizar();
            sucio.push(self.banda);
        }
    }

    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        let Some(sprite) = &self.sprite else { return };
        if self.banda.interseca(recorte).is_none() {
            return;
        }
        // Se compone el sprite de la banda entera con desplazamiento entero:
        // el resultado no depende de la forma del recorte.
        lienzo.draw_pixmap(
            self.banda.x - recorte.x,
            self.banda.y - recorte.y,
            sprite.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }

    fn fps(&self) -> u32 {
        self.fps
    }
}
