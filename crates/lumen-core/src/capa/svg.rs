use super::{avisar_desconocidas, num_rango, Capa, Contexto};
use crate::escena::CapaDef;
use crate::geom::Rect;
use resvg::usvg;
use std::path::Path;

/// Tope de píxeles del SVG rasterizado (16 Mpx).
const MAX_PIXELES: u64 = 16 << 20;

/// Capa estática: el SVG se rasteriza una vez, en la base.
pub struct Svg {
    pix: tiny_skia::Pixmap,
    x: i32,
    y: i32,
}

impl Svg {
    pub fn nueva(
        def: &CapaDef,
        ctx: &Contexto,
        dir: &Path,
        avisos: &mut Vec<String>,
    ) -> Result<Svg, String> {
        let p = &def.params;
        avisar_desconocidas(p, &["archivo", "x", "y", "ancho"], avisos);
        let archivo = p
            .get("archivo")
            .and_then(|v| v.as_str())
            .ok_or("archivo: falta o no es texto")?;
        let x = num_rango(p, "x", 0.8, -4.0, 4.0, avisos);
        let y = num_rango(p, "y", 0.15, -4.0, 4.0, avisos);
        let ancho = num_rango(p, "ancho", 0.08, 0.001, 4.0, avisos);

        let ruta = dir.join(archivo);
        crate::limite_tamano(&ruta)?;
        let datos =
            std::fs::read(&ruta).map_err(|e| format!("no se pudo leer {}: {e}", ruta.display()))?;
        let opt = usvg::Options::default();
        let resolvers = usvg::Resolvers {
            // Sin acceso a archivos ni imágenes incrustadas: solo vectores.
            image_href: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _, _| None),
                resolve_string: Box::new(|_, _, _| None),
            },
        };
        let arbol = usvg::Tree::from_data(&datos, &opt, &resolvers)
            .map_err(|e| format!("SVG inválido ({}): {e}", ruta.display()))?;
        let tam = arbol.size();
        let (sw, sh) = (tam.width() as f64, tam.height() as f64);
        if !(sw > 0.0 && sh > 0.0) {
            return Err("SVG sin tamaño".to_string());
        }
        let w_px = ancho * ctx.ancho as f64;
        let escala = w_px / sw;
        let (pw, ph) = ((sw * escala).ceil(), (sh * escala).ceil());
        if pw < 1.0 || ph < 1.0 || pw * ph > MAX_PIXELES as f64 {
            return Err(format!("tamaño del SVG fuera de rango ({pw}×{ph} px)"));
        }
        let mut pix = tiny_skia::Pixmap::new(pw as u32, ph as u32).ok_or("no cabe en memoria")?;
        resvg::render(
            &arbol,
            tiny_skia::Transform::from_scale(escala as f32, escala as f32),
            &mut pix.as_mut(),
        );
        Ok(Svg {
            pix,
            x: (x * ctx.ancho as f64).round().clamp(-1e9, 1e9) as i32,
            y: (y * ctx.alto as f64).round().clamp(-1e9, 1e9) as i32,
        })
    }
}

impl Capa for Svg {
    fn pintar_base(&self, base: &mut tiny_skia::Pixmap) {
        base.draw_pixmap(
            self.x,
            self.y,
            self.pix.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }

    fn proximo_cambio(&self, _t: f64) -> Option<f64> {
        None
    }

    fn actualizar(&mut self, _t: f64, _sucio: &mut Vec<Rect>) {}

    fn pintar(&self, _lienzo: &mut tiny_skia::Pixmap, _recorte: &Rect) {}

    fn fps(&self) -> u32 {
        1
    }
}
