use super::{avisar_desconocidas, num_rango, Capa, Contexto};
use crate::escena::CapaDef;
use crate::geom::Rect;
use resvg::usvg;
use std::path::{Component, Path};

/// Tope de píxeles del SVG rasterizado: 4 Mpx o la pantalla, lo que sea mayor.
const MIN_TOPE_PIXELES: u64 = 4 << 20;
const MAX_NODOS: usize = 10_000;
const MAX_ANIDADOS: usize = 64;

/// Rechaza SVG con filtros, demasiados nodos o demasiados grupos anidados que
/// exigen capas aisladas (opacidad, máscara, recorte). Recorrido iterativo.
fn validar_arbol(arbol: &usvg::Tree) -> Result<(), String> {
    let mut nodos = 0usize;
    let mut pila: Vec<(&usvg::Group, usize)> = vec![(arbol.root(), 0)];
    while let Some((g, prof)) = pila.pop() {
        if !g.filters().is_empty() {
            return Err("filtros SVG no soportados".to_string());
        }
        let aislado =
            g.isolate() || g.opacity().get() < 1.0 || g.mask().is_some() || g.clip_path().is_some();
        let prof = prof + usize::from(aislado);
        if prof > MAX_ANIDADOS {
            return Err(format!(
                "SVG con más de {MAX_ANIDADOS} grupos anidados con capa propia"
            ));
        }
        for n in g.children() {
            nodos += 1;
            if nodos > MAX_NODOS {
                return Err(format!("SVG con más de {MAX_NODOS} nodos"));
            }
            if let usvg::Node::Group(h) = n {
                pila.push((h, prof));
            }
        }
    }
    Ok(())
}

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

        let rel = Path::new(archivo);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(format!(
                "archivo: ruta no permitida \"{archivo}\" (debe ser relativa, sin \"..\")"
            ));
        }
        let ruta = dir.join(rel);
        let datos = crate::archivo::leer_limitado(&ruta, crate::MAX_ARCHIVO)?;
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
        validar_arbol(&arbol)?;
        let tam = arbol.size();
        let (sw, sh) = (tam.width() as f64, tam.height() as f64);
        if !(sw > 0.0 && sh > 0.0) {
            return Err("SVG sin tamaño".to_string());
        }
        let w_px = ancho * ctx.ancho as f64;
        let escala = w_px / sw;
        let tope = (ctx.ancho as u64 * ctx.alto as u64).max(MIN_TOPE_PIXELES) as f64;
        let (pw, ph) = ((sw * escala).ceil(), (sh * escala).ceil());
        if pw < 1.0 || ph < 1.0 || pw * ph > tope {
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
