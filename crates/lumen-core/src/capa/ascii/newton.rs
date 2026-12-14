//! Modo `newton`: cuna de Newton 3D vista en ligera perspectiva desde
//! arriba-delante. Esferas sombreadas (z-buffer, luz lateral y brillo
//! especular) colgadas de hilos de un marco. Péndulo idealizado: las bolas
//! de los extremos se alternan; la amplitud sigue una envolvente periódica
//! suave. Función pura del tiempo: sin estado.

use super::{centro, entero_rango, num_rango, texto_param, ComunCtx, Generador, Rejilla, NIVELES};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "bolas", "centro", "tamano", "rampa"];

const RAMPA_NEWTON: &str = ".,-~:;=!*#$@";
/// Medidas en unidades de radio de bola.
const LARGO_HILO: f64 = 5.5;
const Y_ARRIBA: f64 = 3.4;
const Y_BASE: f64 = -3.4;
const Z_MARCO: f64 = 1.6;
/// Inclinación de la cámara (rad) y amplitud máxima del péndulo (rad).
const CABECEO: f64 = 0.30;
const AMP_MAX: f64 = 0.45;
/// Periodo de un ciclo completo izquierda-derecha (s) y de la envolvente.
const PERIODO: f64 = 3.0;
const PERIODO_ENV: f64 = 40.0;

struct Newton {
    fps: u32,
    vel: f64,
    bolas: i32,
    rampa: Vec<u8>,
    cx: f64,
    cy: f64,
    /// Celdas por unidad (= radio de bola en celdas).
    k: f64,
    zbuf: Vec<f64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let bolas = entero_rango(p, "bolas", 5, 3, 7, avisos) as i32;
    let tamano = num_rango(p, "tamano", 0.085, 0.01, 0.2, avisos);
    let (fx, fy) = centro(p, (0.5, 0.5), avisos);
    let rampa = texto_param(p, "rampa", RAMPA_NEWTON, true, avisos);
    Box::new(Newton {
        fps: ctx.fps,
        vel,
        bolas,
        rampa,
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        k: tamano * ctx.filas as f64,
        zbuf: vec![0.0; (ctx.cols * ctx.filas) as usize],
    })
}

impl Newton {
    /// Proyección oblicua con cabeceo (escala uniforme: aristas limpias):
    /// celda (x, y) de la rejilla.
    fn proyectar(&self, x: f64, y: f64, z: f64) -> (f64, f64) {
        let (sc, cc) = CABECEO.sin_cos();
        let yc = y * cc - z * sc;
        (self.cx + x * self.k, self.cy - yc * self.k)
    }

    /// Arista continua celda a celda (Bresenham), un carácter por dirección.
    fn linea(&self, rej: &mut Rejilla, a: (f64, f64, f64), b: (f64, f64, f64), nivel: u8) {
        let (a, b) = (self.proyectar(a.0, a.1, a.2), self.proyectar(b.0, b.1, b.2));
        let (mut x, mut y) = (a.0.floor() as i64, a.1.floor() as i64);
        let (x1, y1) = (b.0.floor() as i64, b.1.floor() as i64);
        let (dx, dy) = ((x1 - x).abs(), (y1 - y).abs());
        // Carácter según la pendiente total del segmento.
        let ch = if dx * 5 <= dy * 2 {
            b'|'
        } else if dx * 2 >= dy * 5 {
            b'-'
        } else if (x1 - x) * (y1 - y) > 0 {
            b'\\'
        } else {
            b'/'
        };
        let (sx, sy) = ((x1 - x).signum(), (y1 - y).signum());
        let mut err = dx - dy;
        for _ in 0..8000 {
            if x >= 0 && y >= 0 && x < rej.cols as i64 && y < rej.filas as i64 {
                let c = rej.celdas[(y * rej.cols as i64 + x) as usize];
                if c.1 <= nivel {
                    rej.set(x as i32, y as i32, ch, nivel);
                }
            }
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 > -dy {
                err -= dy;
                x += sx;
            }
            if e2 < dx {
                err += dx;
                y += sy;
            }
        }
    }

    fn bola(&mut self, rej: &mut Rejilla, c: (f64, f64, f64)) {
        let (sx, sy) = self.proyectar(c.0, c.1, c.2);
        let rs = self.k;
        let luz = (-0.35_f64, 0.45_f64, 0.82_f64);
        let ln = (luz.0 * luz.0 + luz.1 * luz.1 + luz.2 * luz.2).sqrt();
        let luz = (luz.0 / ln, luz.1 / ln, luz.2 / ln);
        // Vector intermedio luz-vista para el brillo especular.
        let h = (luz.0, luz.1, luz.2 + 1.0);
        let hn = (h.0 * h.0 + h.1 * h.1 + h.2 * h.2).sqrt();
        let h = (h.0 / hn, h.1 / hn, h.2 / hn);
        let n = self.rampa.len();
        let (cols, filas) = (rej.cols, rej.filas);
        for y in ((sy - rs).floor() as i32).max(0)..=((sy + rs).ceil() as i32).min(filas - 1) {
            for x in ((sx - rs).floor() as i32).max(0)..=((sx + rs).ceil() as i32).min(cols - 1) {
                let nx = (x as f64 + 0.5 - sx) / rs;
                let ny = (sy - (y as f64 + 0.5)) / rs;
                let r2 = nx * nx + ny * ny;
                if r2 > 1.0 {
                    continue;
                }
                let nz = (1.0 - r2).sqrt();
                let i = (y * cols + x) as usize;
                let prof = 10.0 + c.2 + nz;
                if prof <= self.zbuf[i] {
                    continue;
                }
                // Lado nocturno: la celda queda vacía (la esfera tapa el marco).
                let dif = nx * luz.0 + ny * luz.1 + nz * luz.2;
                self.zbuf[i] = prof;
                if dif <= 0.4 {
                    rej.set(x, y, b' ', 0);
                    continue;
                }
                let esp = (nx * h.0 + ny * h.1 + nz * h.2).max(0.0).powi(30);
                let f = (0.9 * ((dif - 0.1) / 0.9).clamp(0.0, 1.0).powf(0.7) + 0.5 * esp)
                    .clamp(0.0, 1.0);
                if f < 0.3 {
                    rej.set(x, y, b' ', 0);
                    continue;
                }
                let idx = ((f * n as f64) as usize).min(n - 1);
                let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
                rej.set(x, y, self.rampa[idx], nivel);
            }
        }
    }
}

impl Generador for Newton {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64 * self.vel;
        rej.limpiar();
        self.zbuf.fill(0.0);
        let n = self.bolas;
        let xw = n as f64 + 2.4;
        let z = Z_MARCO;

        // Marco: dos rieles superiores, cuatro postes y la base.
        for &(sz, sx) in &[(-z, -xw), (z, -xw), (-z, xw), (z, xw)] {
            self.linea(rej, (sx, Y_ARRIBA, sz), (sx, Y_BASE, sz), 2);
        }
        for &y in &[Y_ARRIBA, Y_BASE] {
            for &sz in &[-z, z] {
                self.linea(rej, (-xw, y, sz), (xw, y, sz), 2);
            }
            for &sx in &[-xw, xw] {
                self.linea(rej, (sx, y, -z), (sx, y, z), 2);
            }
        }

        // Péndulo idealizado: bola izquierda y derecha se turnan.
        let env = 0.5 + 0.5 * (TAU * t / PERIODO_ENV).cos();
        let amp = AMP_MAX * (0.55 + 0.45 * env);
        let c = (TAU * t / PERIODO).cos();
        for i in 0..n {
            let x0 = (i as f64 - (n - 1) as f64 / 2.0) * 2.0;
            let ang = if i == 0 {
                -amp * c.max(0.0)
            } else if i == n - 1 {
                amp * (-c).max(0.0)
            } else {
                0.0
            };
            let (s, co) = ang.sin_cos();
            let punta = (
                x0 + (LARGO_HILO - 1.0) * s,
                Y_ARRIBA - (LARGO_HILO - 1.0) * co,
                0.0,
            );
            for &sz in &[-z, z] {
                self.linea(rej, (x0, Y_ARRIBA, sz), punta, 3);
            }
        }
        for i in 0..n {
            let x0 = (i as f64 - (n - 1) as f64 / 2.0) * 2.0;
            let ang = if i == 0 {
                -amp * c.max(0.0)
            } else if i == n - 1 {
                amp * (-c).max(0.0)
            } else {
                0.0
            };
            let (s, co) = ang.sin_cos();
            self.bola(rej, (x0 + LARGO_HILO * s, Y_ARRIBA - LARGO_HILO * co, 0.0));
        }
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(cols: i32, filas: i32, extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols,
            filas,
            semilla: 7,
            fps: 15,
        };
        let p: toml::Table = extra.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    fn calc(g: &mut Box<dyn Generador>, c: i32, f: i32, j: i64) -> Rejilla {
        let mut r = Rejilla::nueva(c, f);
        g.calcular(j, &mut r);
        r
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen(120, 68, ""), gen(120, 68, ""));
        let mut ra = Rejilla::nueva(120, 68);
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        let rb = calc(&mut b, 120, 68, 30);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
    }

    #[test]
    fn cambio_moderado_y_dock_vacio() {
        let mut g = gen(120, 68, "");
        let total = 120 * 68;
        for j in (0..2000).step_by(37) {
            let (r1, r2) = (calc(&mut g, 120, 68, j), calc(&mut g, 120, 68, j + 1));
            let cambio = r1
                .celdas
                .iter()
                .zip(&r2.celdas)
                .filter(|(a, b)| a != b)
                .count();
            assert!(cambio < total / 8, "j={j} cambio: {cambio}");
            for fy in 60..68 {
                for fx in 0..120 {
                    assert_eq!(r1.celdas[(fy * 120 + fx) as usize].1, 0, "dock j={j}");
                }
            }
        }
    }

    #[test]
    fn sin_panico_en_los_limites() {
        for (c, f) in [(1, 1), (400, 225), (120, 68)] {
            for extra in [
                "",
                "bolas = 7\ntamano = 0.2\nvelocidad = 10.0\ncentro = [1.0, 1.0]",
                "bolas = 3\ntamano = 0.01\nvelocidad = 0.0\ncentro = [0, 0]",
            ] {
                let mut g = gen(c, f, extra);
                for j in [0, 1, 1_000_000_000] {
                    calc(&mut g, c, f, j);
                }
            }
        }
    }

    #[test]
    fn bola_central_se_lee_como_circulo() {
        let (c, f) = (200, 112);
        let mut g = gen(c, f, "bolas = 5");
        let r = calc(&mut g, c, f, 0);
        // Radio en celdas = tamano * filas; bola central centrada en x.
        let diam = 2.0 * 0.085 * f as f64;
        let (cx, mut min_y, mut max_y) = (c / 2, i32::MAX, i32::MIN);
        let (mut min_x, mut max_x) = (i32::MAX, i32::MIN);
        // Solo celdas con letras de esfera (nivel > 3) cerca de la central.
        for y in 0..f {
            for x in (cx - 8)..=(cx + 8) {
                if r.celdas[(y * c + x) as usize].1 > 3 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                }
            }
        }
        let (alto, ancho) = ((max_y - min_y + 1) as f64, (max_x - min_x + 1) as f64);
        assert!(
            alto <= diam + 1.5 && alto >= diam * 0.6,
            "alto {alto} diam {diam}"
        );
        assert!(
            ancho <= alto + 1.0 && ancho >= alto * 0.6,
            "ancho {ancho} alto {alto}"
        );
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen(120, 68, "");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("newton: {:?} por tick", t0.elapsed() / 300);
    }
}
