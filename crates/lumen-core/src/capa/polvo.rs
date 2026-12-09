use super::{
    avisar_desconocidas, color, entero_rango, num_rango, pintar_circulo, rango2, rect_circulo,
    semilla_efectiva, Capa, Contexto, Rng,
};
use crate::color::Color;
use crate::escena::CapaDef;
use crate::geom::Rect;

/// Holgura del rect sucio de cada partícula (borde antialias).
const MARGEN: f32 = 2.0;
/// Subdivisiones de píxel de la posición cuantizada (1/8 px).
const SUB: i32 = 8;
/// Lado de las celdas de la rejilla espacial (px).
const CELDA: i32 = 64;

struct Particula {
    /// Posición inicial en el dominio envolvente (px).
    x0: f64,
    y0: f64,
    vx: f64,
    vy: f64,
    r: f32,
    alfa: u8,
    /// Dirección perpendicular unitaria a la deriva (eje del vaivén).
    nx: f64,
    ny: f64,
    /// Amplitud (px), frecuencia angular (rad/s) y fase del vaivén.
    amp: f64,
    w: f64,
    fase: f64,
    /// Posición cuantizada (1/`SUB` px) de lo último informado.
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
    parts: Vec<Particula>,
    /// Rejilla gruesa con los índices de las partículas por celda (se rehace en cada `actualizar`).
    rejilla: Vec<Vec<u32>>,
    cols: i32,
    filas: i32,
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
                "vaiven",
                "periodo_vaiven",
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
        let vaiven = rango2(p, "vaiven", (2.0, 6.0), 0.0, 200.0, avisos);
        let periodo = rango2(p, "periodo_vaiven", (6.0, 14.0), 0.5, 600.0, avisos);
        let direccion = num_rango(p, "direccion", 200.0, -3600.0, 3600.0, avisos);
        let fps = entero_rango(p, "fps", 6, 1, 60, avisos) as u32;

        let cols = (ctx.ancho as i32 + CELDA - 1) / CELDA;
        let filas = (ctx.alto as i32 + CELDA - 1) / CELDA;
        let (ancho, alto) = (ctx.ancho as f64, ctx.alto as f64);
        let margen = ((tamano.1 + vaiven.1) * ctx.escala_px as f64).ceil() + MARGEN as f64 + 1.0;
        let (dw, dh) = (ancho + 2.0 * margen, alto + 2.0 * margen);
        let (dx, dy) = (direccion.to_radians().cos(), direccion.to_radians().sin());
        let mut rng = Rng::new(semilla_efectiva(ctx.semilla) ^ 0x901B0);
        let parts = (0..cantidad)
            .map(|_| {
                // La velocidad es fracción de pantalla (del ancho) por segundo.
                let v = rng.entre(deriva.0, deriva.1) * ancho;
                Particula {
                    x0: rng.f64() * dw,
                    y0: rng.f64() * dh,
                    vx: v * dx,
                    vy: v * dy,
                    nx: -dy,
                    ny: dx,
                    amp: rng.entre(vaiven.0, vaiven.1) * ctx.escala_px as f64,
                    w: std::f64::consts::TAU / rng.entre(periodo.0, periodo.1),
                    fase: rng.f64() * std::f64::consts::TAU,
                    r: (rng.entre(tamano.0, tamano.1) * ctx.escala_px as f64) as f32,
                    alfa: (rng.entre(brillo.0, brillo.1) * (col.a as f64 / 255.0) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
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
            parts,
            rejilla: vec![Vec::new(); (cols * filas) as usize],
            cols,
            filas,
        })
    }

    fn celdas(&self, r: &Rect) -> (i32, i32, i32, i32) {
        let c = |v: i32, n: i32| (v.div_euclid(CELDA)).clamp(0, n - 1);
        (
            c(r.x, self.cols),
            c(r.x.saturating_add(r.w as i32), self.cols),
            c(r.y, self.filas),
            c(r.y.saturating_add(r.h as i32), self.filas),
        )
    }

    /// Índice del tick de la rejilla (múltiplos de 1/fps) vigente en `t`.
    fn indice(&self, t: f64) -> i64 {
        (t.max(0.0) * self.fps as f64 + 1e-6).floor() as i64
    }

    /// Posición cuantizada (1/`SUB` px de pantalla) de la partícula en `t`.
    /// Es función pura de `t` cuantizado a la rejilla de ticks.
    fn posicion(&self, p: &Particula, t: f64) -> (i32, i32) {
        let t = self.indice(t) as f64 / self.fps as f64;
        let (dw, dh) = (
            self.ancho + 2.0 * self.margen,
            self.alto + 2.0 * self.margen,
        );
        // El vaivén se suma tras envolver: no provoca saltos; `margen` lo cubre.
        let off = p.amp * (p.w * t + p.fase).sin();
        let x = (p.x0 + p.vx * t).rem_euclid(dw) - self.margen + off * p.nx;
        let y = (p.y0 + p.vy * t).rem_euclid(dh) - self.margen + off * p.ny;
        let q = SUB as f64;
        ((x * q).round() as i32, (y * q).round() as i32)
    }
}

impl Capa for Polvo {
    fn proximo_cambio(&self, t: f64) -> Option<f64> {
        // Los cambios caen en la rejilla de ticks (múltiplos de 1/fps).
        let moviendose = self
            .parts
            .iter()
            .any(|p| p.alfa > 0 && (p.vx != 0.0 || p.vy != 0.0 || p.amp != 0.0));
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
                sucio.push(rect_circulo(
                    x as f32 / SUB as f32,
                    y as f32 / SUB as f32,
                    p.r,
                    MARGEN,
                ));
            }
            sucio.push(rect_circulo(
                nueva.0 as f32 / SUB as f32,
                nueva.1 as f32 / SUB as f32,
                p.r,
                MARGEN,
            ));
            p.pos = Some(nueva);
        }
        self.parts = partes;
        for c in &mut self.rejilla {
            c.clear();
        }
        for (i, p) in self.parts.iter().enumerate() {
            let Some((x, y)) = p.pos else { continue };
            let r = rect_circulo(x as f32 / SUB as f32, y as f32 / SUB as f32, p.r, MARGEN);
            let (x0, x1, y0, y1) = self.celdas(&r);
            for fy in y0..=y1 {
                for fx in x0..=x1 {
                    self.rejilla[(fy * self.cols + fx) as usize].push(i as u32);
                }
            }
        }
    }

    fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect) {
        let (x0, x1, y0, y1) = self.celdas(recorte);
        let mut cand: Vec<u32> = Vec::new();
        for fy in y0..=y1 {
            for fx in x0..=x1 {
                cand.extend_from_slice(&self.rejilla[(fy * self.cols + fx) as usize]);
            }
        }
        // Orden por índice: el mezclado es el mismo sea cual sea el recorte.
        cand.sort_unstable();
        cand.dedup();
        for i in cand {
            let p = &self.parts[i as usize];
            let Some((x, y)) = p.pos else { continue };
            let (cx, cy) = (x as f32 / SUB as f32, y as f32 / SUB as f32);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn polvo(extra: &str) -> Polvo {
        let e = crate::escena::Escena::desde_str(&format!(
            "[[capa]]\ntipo = \"polvo\"\ncantidad = 40\nfps = 24\n{extra}"
        ))
        .unwrap();
        let ctx = Contexto {
            ancho: 640,
            alto: 360,
            escala_px: 1.0,
            semilla: 1,
        };
        Polvo::nueva(&e.capas[0], &ctx, &mut Vec::new()).unwrap()
    }

    #[test]
    fn velocidad_baja_cambia_en_ticks_consecutivos() {
        let mut c = polvo("deriva = [0.01, 0.02]\nvaiven = [0.0, 0.0]\n");
        let (mut cambios, mut total) = (0, 0);
        let mut ant: Vec<_> = c.parts.iter().map(|p| c.posicion(p, 0.0)).collect();
        for k in 1..=24 {
            let t = k as f64 / 24.0;
            for (i, p) in c.parts.iter().enumerate() {
                let n = c.posicion(p, t);
                total += 1;
                cambios += (n != ant[i]) as u32;
                ant[i] = n;
            }
        }
        // 0.01..0.02 * 640 = 6..13 px/s (<1 px por tick): a 1/8 px cambia siempre.
        assert!(cambios * 10 > total as u32 * 9, "{cambios}/{total}");
        let mut s = Vec::new();
        c.actualizar(0.0, &mut s);
        c.actualizar(1.0 / 24.0, &mut s);
    }

    #[test]
    fn vaiven_mueve_y_es_determinista() {
        let c = polvo("deriva = [0.0, 0.0]\nvaiven = [4.0, 4.0]\nperiodo_vaiven = [2.0, 2.0]\n");
        assert!(c.proximo_cambio(0.0).is_some());
        let p = &c.parts[0];
        assert_ne!(c.posicion(p, 0.0), c.posicion(p, 0.5));
        assert_eq!(c.posicion(p, 0.3), c.posicion(p, 0.3));
    }
}
