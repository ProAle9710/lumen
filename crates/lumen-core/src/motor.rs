use crate::capa::{construir_capa, Capa, Contexto};
use crate::escena::{Escena, Fondo};
use crate::geom::{fusionar, Rect};
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

const EPS: f64 = 1e-9;
const MAX_RECTS: usize = 32;

struct EstadoCapa {
    capa: Box<dyn Capa>,
    ultimo: Option<f64>,
    intervalo: f64,
}

impl EstadoCapa {
    fn vencida(&self, t: f64) -> bool {
        match self.ultimo {
            None => self.capa.proximo_cambio(t).is_some(),
            Some(u) => {
                t + EPS >= u + self.intervalo
                    && self.capa.proximo_cambio(u).is_some_and(|c| c <= t + EPS)
            }
        }
    }

    fn proximo(&self, t: f64) -> Option<f64> {
        match self.ultimo {
            None => self.capa.proximo_cambio(t).map(|_| t),
            Some(u) => self
                .capa
                .proximo_cambio(u)
                .map(|c| c.max(u + self.intervalo).max(t)),
        }
    }
}

pub struct Motor {
    esc: Escena,
    dir: PathBuf,
    ancho: u32,
    alto: u32,
    fps_max: u32,
    semilla: u64,
    base: Pixmap,
    marco: Pixmap,
    capas: Vec<EstadoCapa>,
    avisos: Vec<String>,
}

fn nuevo_pixmap(ancho: u32, alto: u32) -> Pixmap {
    Pixmap::new(ancho.max(1), alto.max(1)).expect("tamaño de pixmap válido")
}

fn pintar_fondo(base: &mut Pixmap, fondo: &Fondo) {
    let (w, h) = (base.width() as f32, base.height() as f32);
    base.fill(tiny_skia::Color::BLACK);
    let rgba = |c: &crate::Color| tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a);
    let mut paint = tiny_skia::Paint::default();
    match fondo {
        Fondo::Color(c) => paint.set_color(rgba(c)),
        Fondo::Degradado { de, a, angulo } => {
            // 0° = izquierda→derecha, 90° = arriba→abajo; la línea cruza el centro
            // y cubre toda la pantalla.
            let rad = angulo.to_radians();
            let (dx, dy) = (rad.cos(), rad.sin());
            let mitad = ((w * dx).abs() + (h * dy).abs()) / 2.0;
            let (cx, cy) = (w / 2.0, h / 2.0);
            let shader = tiny_skia::LinearGradient::new(
                tiny_skia::Point::from_xy(cx - dx * mitad, cy - dy * mitad),
                tiny_skia::Point::from_xy(cx + dx * mitad, cy + dy * mitad),
                vec![
                    tiny_skia::GradientStop::new(0.0, rgba(de)),
                    tiny_skia::GradientStop::new(1.0, rgba(a)),
                ],
                tiny_skia::SpreadMode::Pad,
                Transform::identity(),
            );
            match shader {
                Some(s) => paint.shader = s,
                None => paint.set_color(rgba(de)),
            }
        }
    }
    paint.anti_alias = false;
    if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) {
        base.fill_rect(r, &paint, Transform::identity(), None);
    }
}

fn copiar_region(origen: &Pixmap, destino: &mut Pixmap, r: &Rect) {
    let stride = origen.width() as usize * 4;
    let (x, w) = (r.x as usize * 4, r.w as usize * 4);
    let src = origen.data();
    let dst = destino.data_mut();
    for fila in r.y as usize..(r.y as usize + r.h as usize) {
        let i = fila * stride + x;
        dst[i..i + w].copy_from_slice(&src[i..i + w]);
    }
}

impl Motor {
    pub fn new(
        esc: &Escena,
        dir: &Path,
        ancho: u32,
        alto: u32,
        fps_max: u32,
        semilla: u64,
    ) -> Motor {
        let (ancho, alto) = (ancho.max(1), alto.max(1));
        let fps_max = fps_max.max(1);
        let ctx = Contexto {
            ancho,
            alto,
            escala_px: 1.0,
            semilla,
        };
        let mut base = nuevo_pixmap(ancho, alto);
        pintar_fondo(&mut base, &esc.fondo);
        let mut avisos = esc.avisos.clone();
        let mut capas = Vec::new();
        for (i, def) in esc.capas.iter().enumerate() {
            match construir_capa(def, &ctx, dir) {
                Ok(capa) => {
                    capa.pintar_base(&mut base);
                    let fps = capa.fps().clamp(1, fps_max);
                    capas.push(EstadoCapa {
                        capa,
                        ultimo: None,
                        intervalo: 1.0 / fps as f64,
                    });
                }
                Err(e) => avisos.push(format!("capa {} ({}) omitida: {e}", i + 1, def.tipo)),
            }
        }
        let marco = base.clone();
        Motor {
            esc: esc.clone(),
            dir: dir.to_path_buf(),
            ancho,
            alto,
            fps_max,
            semilla,
            base,
            marco,
            capas,
            avisos,
        }
    }

    pub fn avisos(&self) -> &[String] {
        &self.avisos
    }

    pub fn proximo_tick(&self, t: f64) -> Option<f64> {
        self.capas
            .iter()
            .filter_map(|c| c.proximo(t))
            .min_by(f64::total_cmp)
    }

    /// Una sola actualización por llamada, aunque `t` salte mucho.
    pub fn tick(&mut self, t: f64) -> Vec<Rect> {
        let mut sucio = Vec::new();
        for c in &mut self.capas {
            if c.vencida(t) {
                c.capa.actualizar(t, &mut sucio);
                c.ultimo = Some(t);
            }
        }
        let recortados = sucio
            .iter()
            .filter_map(|r| r.recortar(self.ancho, self.alto))
            .collect();
        let rects = fusionar(recortados, MAX_RECTS);
        for r in &rects {
            copiar_region(&self.base, &mut self.marco, r);
            for c in &self.capas {
                c.capa.pintar(&mut self.marco, r);
            }
        }
        rects
    }

    pub fn marco(&self) -> &Pixmap {
        &self.marco
    }

    /// Equivale a crear un motor nuevo con el tamaño dado.
    pub fn redimensionar(&mut self, ancho: u32, alto: u32) {
        *self = Motor::new(
            &self.esc,
            &self.dir,
            ancho,
            alto,
            self.fps_max,
            self.semilla,
        );
    }

    /// Referencia independiente: motor nuevo, estado en `t`, repintado completo.
    pub fn render_completo(
        esc: &Escena,
        dir: &Path,
        ancho: u32,
        alto: u32,
        semilla: u64,
        t: f64,
    ) -> Pixmap {
        let mut m = Motor::new(esc, dir, ancho, alto, 60, semilla);
        let mut descartado = Vec::new();
        for c in &mut m.capas {
            c.capa.actualizar(t, &mut descartado);
        }
        let todo = Rect {
            x: 0,
            y: 0,
            w: m.ancho,
            h: m.alto,
        };
        m.marco = m.base.clone();
        for c in &m.capas {
            c.capa.pintar(&mut m.marco, &todo);
        }
        m.marco
    }
}
