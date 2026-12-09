use crate::capa::{construir_capa, Capa, Contexto};
use crate::escena::{Escena, Fondo};
use crate::geom::{fusionar, Rect};
use std::path::{Path, PathBuf};
use tiny_skia::{Pixmap, Transform};

const EPS: f64 = 1e-9;
/// Máximo de rects por tick; por encima, `fusionar` los agrupa en rejilla.
pub const MAX_RECTS_TICK: usize = 256;

struct EstadoCapa {
    capa: Box<dyn Capa>,
    ultimo: Option<f64>,
    intervalo: f64,
}

impl EstadoCapa {
    fn vencida(&self, t: f64) -> bool {
        match self.ultimo {
            None => true,
            // El límite de fps solo gobierna cuándo se programa el tick
            // (`proximo`); si otro tick ya ocurre, una capa con cambio
            // pendiente se actualiza para que el marco sea exacto.
            Some(u) => self.capa.proximo_cambio(u).is_some_and(|c| c <= t + EPS),
        }
    }

    fn proximo(&self, t: f64) -> Option<f64> {
        match self.ultimo {
            None => Some(t),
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
    escala_px: f32,
    base: Pixmap,
    marco: Pixmap,
    capas: Vec<EstadoCapa>,
    avisos: Vec<String>,
    scratch: Vec<u8>,
    completo: bool,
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

/// Copia la región `r` de `origen` (pantalla) a `destino` (del tamaño de `r`).
fn extraer(origen: &Pixmap, r: &Rect, destino: &mut Pixmap) {
    let stride = origen.width() as usize * 4;
    let w = r.w as usize * 4;
    let src = origen.data();
    let dst = destino.data_mut();
    for fila in 0..r.h as usize {
        let i = (r.y as usize + fila) * stride + r.x as usize * 4;
        dst[fila * w..(fila + 1) * w].copy_from_slice(&src[i..i + w]);
    }
}

/// Copia `origen` (del tamaño de `r`) a la región `r` de `destino` (pantalla).
fn volcar(origen: &Pixmap, r: &Rect, destino: &mut Pixmap) {
    let stride = destino.width() as usize * 4;
    let w = r.w as usize * 4;
    let src = origen.data();
    let dst = destino.data_mut();
    for fila in 0..r.h as usize {
        let i = (r.y as usize + fila) * stride + r.x as usize * 4;
        dst[i..i + w].copy_from_slice(&src[fila * w..(fila + 1) * w]);
    }
}

fn construir(
    esc: &Escena,
    dir: &Path,
    ancho: u32,
    alto: u32,
    escala_px: f32,
    fps_max: u32,
    semilla: u64,
) -> (Pixmap, Vec<EstadoCapa>, Vec<String>) {
    let ctx = Contexto {
        ancho,
        alto,
        escala_px,
        semilla,
    };
    let mut base = nuevo_pixmap(ancho, alto);
    pintar_fondo(&mut base, &esc.fondo);
    let mut avisos = esc.avisos.clone();
    let mut capas = Vec::new();
    for (i, def) in esc.capas.iter().enumerate() {
        match construir_capa(def, &ctx, dir, &mut avisos) {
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
    (base, capas, avisos)
}

impl Motor {
    /// `escala_px`: factor de los px lógicos de los params a px del lienzo
    /// (ver `Contexto`).
    pub fn new(
        esc: &Escena,
        dir: &Path,
        ancho: u32,
        alto: u32,
        escala_px: f32,
        fps_max: u32,
        semilla: u64,
    ) -> Motor {
        let (ancho, alto) = (ancho.max(1), alto.max(1));
        let fps_max = fps_max.max(1);
        let (base, capas, avisos) = construir(esc, dir, ancho, alto, escala_px, fps_max, semilla);
        let marco = base.clone();
        Motor {
            esc: esc.clone(),
            dir: dir.to_path_buf(),
            ancho,
            alto,
            fps_max,
            semilla,
            escala_px,
            base,
            marco,
            capas,
            avisos,
            scratch: Vec::new(),
            completo: false,
        }
    }

    /// Rect de pantalla completa.
    pub fn rect_total(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.ancho,
            h: self.alto,
        }
    }

    /// El próximo `tick` repinta y devuelve la pantalla completa.
    pub fn forzar_completo(&mut self) {
        self.completo = true;
    }

    /// Capacidad en bytes del buffer de trabajo (para tests).
    #[doc(hidden)]
    pub fn capacidad_scratch(&self) -> usize {
        self.scratch.capacity()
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
        let rects = if self.completo {
            self.completo = false;
            vec![self.rect_total()]
        } else {
            let recortados = sucio
                .iter()
                .filter_map(|r| r.recortar(self.ancho, self.alto))
                .collect();
            fusionar(recortados, MAX_RECTS_TICK)
        };
        let total = self.rect_total();
        for r in &rects {
            if *r == total {
                // Pantalla completa: directo al marco, sin crecer el buffer.
                self.marco.data_mut().copy_from_slice(self.base.data());
                for c in &self.capas {
                    c.capa.pintar(&mut self.marco, r);
                }
                continue;
            }
            let mut buf = std::mem::take(&mut self.scratch);
            buf.resize(r.w as usize * r.h as usize * 4, 0);
            let size = tiny_skia::IntSize::from_wh(r.w, r.h).expect("rect no vacío");
            let mut lienzo = Pixmap::from_vec(buf, size).expect("tamaño de buffer exacto");
            extraer(&self.base, r, &mut lienzo);
            for c in &self.capas {
                c.capa.pintar(&mut lienzo, r);
            }
            volcar(&lienzo, r, &mut self.marco);
            self.scratch = lienzo.take();
        }
        rects
    }

    pub fn marco(&self) -> &Pixmap {
        &self.marco
    }

    /// Cambia el tope de fps sin reconstruir las capas.
    pub fn set_fps_max(&mut self, fps_max: u32) {
        self.fps_max = fps_max.max(1);
        for c in &mut self.capas {
            c.intervalo = 1.0 / c.capa.fps().clamp(1, self.fps_max) as f64;
        }
    }

    /// `true` si el marco aún no se ha pintado entero (primer cuadro, tras redimensionar).
    pub fn pendiente_completo(&self) -> bool {
        self.completo
    }

    /// Equivale a crear un motor nuevo con el tamaño dado; el próximo `tick`
    /// devuelve la pantalla completa.
    pub fn redimensionar(&mut self, ancho: u32, alto: u32) {
        self.ancho = ancho.max(1);
        self.alto = alto.max(1);
        let (base, capas, avisos) = construir(
            &self.esc,
            &self.dir,
            self.ancho,
            self.alto,
            self.escala_px,
            self.fps_max,
            self.semilla,
        );
        self.marco = base.clone();
        self.base = base;
        self.capas = capas;
        self.avisos = avisos;
        self.completo = true;
    }

    /// Referencia independiente: motor nuevo, estado en `t`, repintado completo.
    pub fn render_completo(
        esc: &Escena,
        dir: &Path,
        ancho: u32,
        alto: u32,
        escala_px: f32,
        semilla: u64,
        t: f64,
    ) -> Pixmap {
        let mut m = Motor::new(esc, dir, ancho, alto, escala_px, 60, semilla);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Capa estática sin cambios futuros: solo pinta tras su primer `actualizar`.
    struct Fija {
        rect: Rect,
        lista: bool,
    }

    impl Capa for Fija {
        fn proximo_cambio(&self, _t: f64) -> Option<f64> {
            None
        }
        fn actualizar(&mut self, _t: f64, sucio: &mut Vec<Rect>) {
            if !self.lista {
                self.lista = true;
                sucio.push(self.rect);
            }
        }
        fn pintar(&self, lienzo: &mut Pixmap, recorte: &Rect) {
            if !self.lista || self.rect.interseca(recorte).is_none() {
                return;
            }
            let r = self.rect;
            let sr =
                tiny_skia::Rect::from_xywh(r.x as f32, r.y as f32, r.w as f32, r.h as f32).unwrap();
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(0, 0, 255, 255);
            paint.anti_alias = false;
            let t = Transform::from_translate(-recorte.x as f32, -recorte.y as f32);
            lienzo.fill_rect(sr, &paint, t, None);
        }
        fn fps(&self) -> u32 {
            1
        }
    }

    fn pixel(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width() + x) * 4) as usize;
        p.data()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn capa_sin_cambios_se_inicializa_en_el_primer_tick() {
        let esc = Escena::desde_str("[[capa]]\ntipo = \"parpadeo\"\nlado = 20\n").unwrap();
        let mut m = Motor::new(&esc, Path::new("."), 100, 100, 1.0, 10, 1);
        let rect = Rect {
            x: 55,
            y: 55,
            w: 10,
            h: 10,
        };
        m.capas.push(EstadoCapa {
            capa: Box::new(Fija { rect, lista: false }),
            ultimo: None,
            intervalo: 1.0,
        });
        assert_eq!(m.proximo_tick(0.0), Some(0.0));
        m.tick(0.0);
        // El parpadeo (50,50,20,20) se apaga y repinta una región que solapa la fija.
        m.tick(0.6);
        assert_eq!(pixel(m.marco(), 60, 60), [0, 0, 255, 255]);
        assert_eq!(pixel(m.marco(), 51, 51), [0, 0, 0, 255]);
    }
}
