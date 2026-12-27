//! Modo `medusas`: medusas bioluminiscentes que flotan en el océano oscuro.
//! Campana 3D sombreada que late y sube con cada pulso, tentáculos que
//! ondulan con retardo y plancton tenue. Función pura del tiempo: sin
//! estado. Cada medusa recorre un ciclo periódico (de abajo a arriba) y
//! reaparece con otra posición cuando está fuera de pantalla.

use super::{
    esc_diseno, hash, num_rango, texto_param, unitario, ComunCtx, Generador, Rejilla, NIVELES,
};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["medusas", "velocidad", "tamano", "rampa"];

const RAMPA_MEDUSAS: &str = ".,-~:;=!*#$@";
/// Fracción inferior de la pantalla (dock) donde no se dibuja nada.
const ZONA_DOCK: f64 = 0.12;

struct Tentaculo {
    /// Posición en la campana (-1..1), brazo oral (grueso), fase, amplitud
    /// y longitud relativa.
    pos: f64,
    brazo: bool,
    fase: f64,
    amp: f64,
    largo: f64,
}

struct Medusa {
    id: i64,
    /// 0 (lejana) .. 1 (cercana) y brillo asociado.
    tenue: f64,
    radio: f64,
    largo: f64,
    /// Altura del vaivén de cada pulso y del recorrido completo.
    surge: f64,
    pulso: f64,
    fase_pulso: f64,
    ciclo: f64,
    desfase: f64,
    deriva_amp: f64,
    deriva_per: f64,
    deriva_fase: f64,
    tentaculos: Vec<Tentaculo>,
}

struct Plancton {
    x: f64,
    y: f64,
    vy: f64,
    fase: f64,
}

struct Medusas {
    fps: u32,
    vel: f64,
    semilla: u64,
    rampa: Vec<u8>,
    cols: f64,
    limite: i32,
    medusas: Vec<Medusa>,
    plancton: Vec<Plancton>,
}

/// Distancia (filas) por encima de la pantalla a la que debe quedar el punto
/// más bajo de la medusa (festón y tentáculos incluidos, más 4 celdas) antes
/// de reaparecer abajo.
fn margen_fin(radio: f64, largo: f64, surge: f64) -> f64 {
    // Festón máximo: 0.44·ry con ry ≤ 1.25·radio; se cuenta 0.6 de él.
    largo * 1.25 + 0.6 * 0.55 * radio + radio * 0.55 + surge + 6.0
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    Box::new(construir(p, ctx, avisos))
}

fn construir(p: &toml::Table, ctx: &ComunCtx, avisos: &mut Vec<String>) -> Medusas {
    let n = super::entero_rango(p, "medusas", 4, 1, 8, avisos) as usize;
    let tamano = num_rango(p, "tamano", 0.09, 0.02, 0.3, avisos);
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let rampa = texto_param(p, "rampa", RAMPA_MEDUSAS, true, avisos);
    let (cols, filas) = (ctx.cols as f64, ctx.filas as f64);
    let limite = (filas * (1.0 - ZONA_DOCK)).floor() as i32;
    let lim = limite as f64;
    let esc = esc_diseno(ctx.filas);
    let h = |a: i64, b: i64| unitario(hash(ctx.semilla, a, b, 77));

    let mut medusas: Vec<Medusa> = (0..n as i64)
        .map(|i| {
            // Reparto de profundidades por razón áurea con algo de azar.
            let q = (((i + 1) as f64) * 0.618 + 0.12 * h(i, 0)).fract();
            let escala = 0.5 + 0.5 * q;
            let radio = (tamano * filas * escala * 1.2).max(0.6);
            let largo = radio * (3.4 + 1.0 * h(i, 1));
            let surge = 0.45 * radio;
            let v = esc * (0.5 + 1.5 * q) * (0.8 + 0.4 * h(i, 2));
            let recorrido = lim + 1.3 * radio + surge + 1.0 + margen_fin(radio, largo, surge);
            // 3 brazos orales centrales y 1-3 tentáculos finos y largos.
            let finos = 1 + (q * 2.99) as usize;
            let brazos = 2 + (q > 0.5) as usize;
            let tentaculos: Vec<Tentaculo> = (0..brazos + finos)
                .map(|k| {
                    let brazo = k < brazos;
                    let pos = if brazo {
                        (k as f64 - (brazos - 1) as f64 / 2.0) * 0.45
                            + 0.05 * (h(i, 10 + k as i64) - 0.5)
                    } else {
                        let lado = if k % 2 == 0 { 1.0 } else { -1.0 };
                        lado * (0.62 + 0.25 * h(i, 10 + k as i64))
                    };
                    Tentaculo {
                        pos,
                        brazo,
                        fase: TAU * h(i, 30 + k as i64),
                        amp: radio
                            * if brazo { 0.2 } else { 0.38 }
                            * (0.8 + 0.4 * h(i, 50 + k as i64)),
                        largo: if brazo {
                            0.7 + 0.2 * h(i, 70 + k as i64)
                        } else {
                            1.0 + 0.25 * h(i, 70 + k as i64)
                        },
                    }
                })
                .collect();
            Medusa {
                id: i,
                tenue: 0.3 + 0.7 * q,
                radio,
                largo,
                surge,
                pulso: (3.2 + 1.4 * (1.0 - q)) * (0.9 + 0.2 * h(i, 3)),
                fase_pulso: h(i, 4),
                ciclo: recorrido / v,
                desfase: h(i, 5),
                deriva_amp: cols * 0.035 * (0.5 + h(i, 6)),
                deriva_per: 14.0 + 12.0 * h(i, 7),
                deriva_fase: TAU * h(i, 8),
                tentaculos,
            }
        })
        .collect();
    // Las lejanas primero: las cercanas se pintan encima.
    medusas.sort_by(|a, b| a.tenue.total_cmp(&b.tenue));

    let np = ((ctx.cols * ctx.filas) as f64 / 220.0).clamp(0.0, 60.0) as i64;
    let plancton = (0..np)
        .map(|i| Plancton {
            x: h(i, 100),
            y: h(i, 101),
            vy: esc * (0.3 + 0.5 * h(i, 102)),
            fase: TAU * h(i, 103),
        })
        .collect();

    Medusas {
        fps: ctx.fps,
        vel,
        semilla: ctx.semilla,
        rampa,
        cols,
        limite,
        medusas,
        plancton,
    }
}

impl Medusas {
    /// Celda (carácter, nivel): el carácter sale de la luminancia `f` sobre
    /// la rampa; el nivel, de ese índice atenuado por `dim` (profundidad y
    /// fundido del dock).
    fn celda(&self, f: f64, dim: f64) -> Option<(u8, u8)> {
        if f < 0.05 {
            return None;
        }
        let n = self.rampa.len();
        let idx = ((f.clamp(0.0, 1.0) * n as f64) as usize).min(n - 1);
        let nivel = (1 + idx * (NIVELES as usize - 1) / (n - 1).max(1)) as f64 * dim;
        (nivel >= 0.6).then(|| (self.rampa[idx], nivel.round().max(1.0) as u8))
    }

    fn poner(&self, rej: &mut Rejilla, x: i32, y: i32, ch: u8, nivel: u8) {
        if y < self.limite {
            rej.set(x, y, ch, nivel);
        }
    }

    fn dibujar(&self, m: &Medusa, ts: f64, rej: &mut Rejilla) {
        let lim = self.limite as f64;
        let w = ts / m.ciclo + m.desfase;
        let (k, u) = (w.floor(), w - w.floor());
        let x0 = self.cols * (0.1 + 0.8 * unitario(hash(self.semilla, m.id, k as i64, 1)));
        let ang_d = TAU * ts / m.deriva_per + m.deriva_fase;
        let cx = x0 + m.deriva_amp * ang_d.sin();
        // Velocidad lateral de la deriva (los tentáculos la arrastran).
        let vx = m.deriva_amp * TAU / m.deriva_per * ang_d.cos();
        let p = ts / m.pulso + m.fase_pulso;
        let (sp, cp) = (TAU * p).sin_cos();
        let y_ini = lim + 1.3 * m.radio + m.surge + 1.0;
        let y_fin = -margen_fin(m.radio, m.largo, m.surge);
        let cy = y_ini + u * (y_fin - y_ini) + m.surge * cp;
        // Contraída (sp > 0): alta y estrecha; expandida: plana y ancha.
        let rx = m.radio * (1.0 - 0.22 * sp);
        let ry = m.radio * (0.95 + 0.3 * sp);
        let ancho_fade = (lim * 0.2).max(1.0);
        let fundido = |y: f64| ((lim - y) / ancho_fade).clamp(0.0, 1.0);

        // Tentáculos: curvas continuas con una onda que baja con retardo.
        let festa = ry * (0.3 + 0.14 * (-sp));
        let fila0 = (cy + festa * 0.6).floor() as i32 + 1;
        for t in &m.tentaculos {
            let largo = m.largo * t.largo;
            let xa = cx + t.pos * rx * 0.8;
            let lam = 6.0 * esc_diseno(rej.filas) + 0.5 * m.radio;
            let pos_x = |s: f64| {
                let fr = (s / largo).clamp(0.0, 1.0);
                xa + t.amp * fr.powf(1.1) * (TAU * (p - s / lam) + t.fase).sin() - vx * 0.12 * s
            };
            let mut s = 0.0;
            while s <= largo {
                let fila = fila0 + s as i32;
                if fila >= self.limite {
                    break;
                }
                let fr = s / largo;
                let fade = fundido(fila as f64);
                let base = if t.brazo {
                    2.4 + 2.6 * (1.0 - fr)
                } else {
                    1.0 + 1.8 * (1.0 - fr)
                };
                let lv = base * m.tenue * fade;
                if lv >= 0.6 && fila >= 0 {
                    let x = pos_x(s);
                    let pend = pos_x(s + 0.5) - pos_x((s - 0.5).max(0.0));
                    let (xi, nivel) = (x.round() as i32, lv.round().max(1.0) as u8);
                    let ch = if pend > 0.45 {
                        b')'
                    } else if pend < -0.45 {
                        b'('
                    } else if t.brazo || fr < 0.6 {
                        b'|'
                    } else if fr < 0.9 {
                        b':'
                    } else {
                        b'\''
                    };
                    self.poner(rej, xi, fila, ch, nivel);
                }
                s += 1.0;
            }
        }

        // Campana: media elipse sombreada por su normal, con fresnel y borde
        // inferior festoneado que se abre y cierra con el pulso.
        let luz = (-0.5_f64, 0.65_f64, 0.58_f64);
        let ln = (luz.0 * luz.0 + luz.1 * luz.1 + luz.2 * luz.2).sqrt();
        let luz = (luz.0 / ln, luz.1 / ln, luz.2 / ln);
        let brillo = m.tenue * (1.0 + 0.12 * sp);
        let (y_a, y_b) = (
            (cy - ry - 1.0).floor() as i32,
            (cy + festa + 2.0).ceil() as i32,
        );
        let (x_a, x_b) = (
            (cx - rx - 1.0).floor() as i32,
            (cx + rx + 1.0).ceil() as i32,
        );
        for y in y_a.max(0)..=y_b.min(self.limite - 1) {
            let dim = brillo * fundido(y as f64);
            for x in x_a..=x_b {
                let dx = (x as f64 + 0.5 - cx) / rx;
                let dy = (cy - (y as f64 + 0.5)) / ry;
                let f = if dy >= 0.0 {
                    let r2 = dx * dx + dy * dy;
                    if r2 > 1.0 {
                        continue;
                    }
                    let nz = (1.0 - r2).sqrt();
                    let dif = (dx * luz.0 + dy * luz.1 + nz * luz.2).max(0.0);
                    let fres = (1.0 - nz).powf(1.6);
                    0.04 + 0.62 * dif.powf(1.25) + 0.5 * fres + 0.18 * dy
                } else {
                    // Faldón: lóbulos que cuelgan bajo el borde de la cúpula.
                    let prof = -dy * ry;
                    let lobulo = festa * (0.5 + 0.5 * (4.0 * std::f64::consts::PI * dx).cos());
                    if dx.abs() > 1.0 - 0.3 * prof / ry || prof > lobulo {
                        continue;
                    }
                    0.72 - 0.3 * prof / festa.max(0.5) - 0.12 * dx
                };
                if let Some((ch, nivel)) = self.celda(f, dim) {
                    rej.set(x, y, ch, nivel);
                }
            }
        }
    }
}

impl Generador for Medusas {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        rej.limpiar();
        let ts = j as f64 / self.fps as f64 * self.vel;
        let lim = self.limite as f64;
        // Plancton: cae despacio y solo brilla entre su aparición y su fin.
        for q in &self.plancton {
            let y = (q.y + ts * q.vy / lim.max(1.0)).fract() * lim;
            let pico = (std::f64::consts::PI * y / lim.max(1.0)).sin();
            let titileo = 0.5 + 0.5 * (ts * 0.9 + q.fase).sin();
            let inten = pico * pico * titileo;
            // Nivel continuo con la intensidad; solo es vacío con intensidad
            // casi nula (aparece y se va como un fundido).
            if inten > 0.02 {
                let nivel = 1 + (inten * 2.0) as u8;
                let x = q.x * self.cols + 1.5 * esc_diseno(rej.filas) * (ts * 0.3 + q.fase).sin();
                self.poner(rej, x.floor() as i32, y as i32, b'.', nivel);
            }
        }
        for m in &self.medusas {
            self.dibujar(m, ts, rej);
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

    fn visibles(r: &Rejilla) -> usize {
        r.celdas.iter().filter(|c| c.1 > 0).count()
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
        let mut maximo = 0;
        for j in (0..3000).step_by(97) {
            let v = visibles(&calc(&mut a, 120, 68, j));
            assert!(v < 120 * 68 / 2, "j={j} visibles: {v}");
            maximo = maximo.max(v);
        }
        assert!(maximo > 100, "máximo visible: {maximo}");
    }

    #[test]
    fn cambio_moderado_y_dock_vacio() {
        let mut g = gen(120, 68, "");
        let total = 120 * 68;
        for j in (0..4000).step_by(131) {
            let (r1, r2) = (calc(&mut g, 120, 68, j), calc(&mut g, 120, 68, j + 1));
            let cambio = r1
                .celdas
                .iter()
                .zip(&r2.celdas)
                .filter(|(a, b)| a != b)
                .count();
            assert!(cambio < total / 6, "j={j} cambio: {cambio}");
            for fy in 60..68 {
                for fx in 0..120 {
                    assert_eq!(r1.celdas[(fy * 120 + fx) as usize].1, 0, "dock j={j}");
                }
            }
        }
    }

    #[test]
    fn reaparece_fuera_de_pantalla() {
        for (c, f) in [(120, 68), (400, 225)] {
            for tam in ["0.3", "0.02", "0.09"] {
                let ctx = ComunCtx {
                    cols: c,
                    filas: f,
                    semilla: 7,
                    fps: 15,
                };
                let p: toml::Table = format!("medusas = 8\ntamano = {tam}").parse().unwrap();
                let g = construir(&p, &ctx, &mut Vec::new());
                for m in &g.medusas {
                    for k in 1..=4 {
                        let jc = (k as f64 - m.desfase) * m.ciclo * g.fps as f64;
                        let despues = jc.ceil() as i64;
                        for j in [despues - 1, despues] {
                            let mut r = Rejilla::nueva(c, f);
                            g.dibujar(m, j as f64 / g.fps as f64, &mut r);
                            let hay = r.celdas.iter().any(|x| x.1 > 0);
                            assert!(!hay, "{c}x{f} tam {tam} k={k} j={j}");
                        }
                    }
                }
            }
        }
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
        eprintln!("medusas: {:?} por tick", t0.elapsed() / 300);
    }

    #[test]
    fn sin_panico_en_los_limites() {
        for (c, f) in [(1, 1), (400, 225), (120, 68)] {
            for extra in [
                "",
                "medusas = 8\ntamano = 0.3\nvelocidad = 10.0",
                "medusas = 1\ntamano = 0.02\nvelocidad = 0.0",
            ] {
                let mut g = gen(c, f, extra);
                for j in [0, 1, 1_000_000_000] {
                    calc(&mut g, c, f, j);
                }
            }
        }
    }
}
