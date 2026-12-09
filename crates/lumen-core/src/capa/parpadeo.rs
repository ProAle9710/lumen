use super::{avisar_desconocidas, color, num, Capa, Contexto};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;

/// Capa de prueba: un cuadrado visible en la primera mitad de cada periodo.
pub struct Parpadeo {
    rect: Rect,
    periodo: f64,
    color: Color,
    visible: bool,
}

impl Parpadeo {
    pub fn nueva(
        def: &CapaDef,
        ctx: &Contexto,
        avisos: &mut Vec<String>,
    ) -> Result<Parpadeo, String> {
        let p = &def.params;
        avisar_desconocidas(p, &["x", "y", "lado", "periodo", "color"], avisos);
        let x = num(p, "x", 0.5, avisos);
        let y = num(p, "y", 0.5, avisos);
        let lado = (num(p, "lado", 8.0, avisos) * ctx.escala_px as f64)
            .round()
            .clamp(1.0, 16384.0) as u32;
        let periodo = num(p, "periodo", 1.0, avisos);
        if periodo <= 0.0 {
            return Err("periodo: debe ser mayor que 0".to_string());
        }
        let color = color(
            p,
            "color",
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        )?;
        Ok(Parpadeo {
            rect: Rect {
                x: (x * ctx.ancho as f64).round().clamp(-1e9, 1e9) as i32,
                y: (y * ctx.alto as f64).round().clamp(-1e9, 1e9) as i32,
                w: lado,
                h: lado,
            },
            periodo,
            color,
            visible: false,
        })
    }

    fn visible_en(&self, t: f64) -> bool {
        t.rem_euclid(self.periodo) < self.periodo / 2.0
    }
}

impl Capa for Parpadeo {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        let fase = t.rem_euclid(self.periodo);
        let inicio = t - fase;
        Some(if fase < self.periodo / 2.0 {
            inicio + self.periodo / 2.0
        } else {
            inicio + self.periodo
        })
    }

    fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>) {
        let ahora = self.visible_en(t);
        if ahora != self.visible {
            self.visible = ahora;
            sucio.push(self.rect);
        }
    }

    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        if !self.visible || self.rect.interseca(recorte).is_none() {
            return;
        }
        let r = self.rect;
        let Some(sr) = tiny_skia::Rect::from_xywh(r.x as f32, r.y as f32, r.w as f32, r.h as f32)
        else {
            return;
        };
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(self.color.r, self.color.g, self.color.b, self.color.a);
        paint.anti_alias = false;
        let t = tiny_skia::Transform::from_translate(-recorte.x as f32, -recorte.y as f32);
        lienzo.fill_rect(sr, &paint, t, None);
    }

    fn fps(&self) -> u32 {
        60
    }
}
