//! Modo `oceano`: mar de noche como paisaje de líneas (líneas ocultas). Se
//! muestrean N curvas de profundidad (de cerca a lejos) y cada una se proyecta
//! en perspectiva con un "horizonte flotante" por columna: las olas cercanas
//! tapan las lejanas. El carácter sale de la pendiente de la curva; la luna
//! deja una columna de destellos que titilan. Función pura del tick.

use super::{
    curvas_mar, esc_diseno, hash, num_rango, suave, sumar_onda, unitario, ComunCtx, Generador,
    Rejilla, NIVELES,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["horizonte", "velocidad", "altura", "luna"];

/// Altura de la cámara sobre el agua y curvas de profundidad (con 68 filas).
const CAMARA: f64 = 3.0;
const CURVAS: usize = 36;
const Z_LEJOS: f64 = 60.0;

/// Onda: número de onda (kx, kz), amplitud, frecuencia y fase.
struct Onda {
    kx: f64,
    kz: f64,
    amp: f64,
    w: f64,
    fase: f64,
}

struct Oceano {
    fps: u32,
    /// Celdas por unidad de diseño (`esc_diseno`).
    esc: f64,
    vel: f64,
    olas: Vec<Onda>,
    luna: bool,
    semilla: u64,
    hy: f64,
    cx: f64,
    foco: f64,
    /// Profundidades de las curvas, de cerca a lejos.
    zs: Vec<f64>,
    lx: f64,
    ly: f64,
    lr: f64,
    /// Horizonte flotante (reutilizado entre ticks).
    tope: Vec<f64>,
    ys: Vec<f64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let hor = num_rango(p, "horizonte", 0.4, 0.1, 0.9, avisos);
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let altura = num_rango(p, "altura", 0.12, 0.0, 0.25, avisos);
    let luna = match p.get("luna") {
        None => true,
        Some(toml::Value::Boolean(b)) => *b,
        Some(_) => {
            avisos.push("luna: se esperaba true/false, se usa true".into());
            true
        }
    };
    let (cols, filas) = (ctx.cols as f64, ctx.filas as f64);
    // (ángulo respecto a +Z en grados, longitud de onda, amplitud relativa)
    let defs = [
        (0.0, 7.0, 1.0),
        (18.0, 4.6, 0.6),
        (-22.0, 3.2, 0.4),
        (8.0, 10.0, 0.7),
    ];
    let olas = defs
        .iter()
        .enumerate()
        .map(|(i, &(ang, lon, a))| {
            let k = std::f64::consts::TAU / lon;
            let ang = f64::to_radians(ang);
            Onda {
                kx: k * ang.sin(),
                kz: k * ang.cos(),
                amp: altura * 4.0 * a,
                w: 0.6 * k.sqrt(),
                fase: i as f64 * 1.7,
            }
        })
        .collect();
    let hy = hor * filas;
    let foco = 0.6 * filas;
    // La curva más cercana cae en la última fila.
    let z_cerca = (CAMARA * foco / (filas - hy - 1.0).max(1.0)).max(1.0);
    let curvas = curvas_mar(CURVAS, ctx.filas);
    let r = (Z_LEJOS / z_cerca).powf(1.0 / (curvas - 1) as f64);
    let zs = (0..curvas).map(|i| z_cerca * r.powi(i as i32)).collect();
    Box::new(Oceano {
        fps: ctx.fps,
        esc: esc_diseno(ctx.filas),
        vel,
        olas,
        luna,
        semilla: ctx.semilla,
        hy,
        cx: cols / 2.0,
        foco,
        zs,
        lx: cols * 0.6,
        ly: (hy - 0.2 * filas).max(0.055 * filas + 1.0),
        lr: 0.055 * filas,
        tope: vec![0.0; ctx.cols as usize],
        ys: vec![0.0; ctx.cols as usize],
    })
}

impl Generador for Oceano {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let tr = j as f64 / self.fps as f64;
        let t = tr * self.vel;
        let (cols, filas) = (rej.cols, rej.filas);
        rej.limpiar();
        // Luna: disco redondo con borde suavizado (cobertura) y esfera iluminada de frente.
        if self.luna {
            const LUNA: &[u8] = b".:-=+*#@";
            let r = self.lr;
            for fy in 0..filas {
                for fx in 0..cols {
                    let (dx, dy) = (fx as f64 + 0.5 - self.lx, fy as f64 + 0.5 - self.ly);
                    let d = (dx * dx + dy * dy).sqrt();
                    let cob = (r + 0.5 - d).clamp(0.0, 1.0);
                    if cob <= 0.0 {
                        continue;
                    }
                    let nz = (1.0 - (d / r).min(1.0).powi(2)).sqrt();
                    let f = (0.15 + 0.85 * nz) * (0.35 + 0.65 * cob);
                    let idx = ((f * LUNA.len() as f64) as usize).min(LUNA.len() - 1);
                    rej.set(
                        fx,
                        fy,
                        LUNA[idx],
                        1 + (idx * (NIVELES as usize - 1) / (LUNA.len() - 1)) as u8,
                    );
                }
            }
        }
        self.tope.fill(filas as f64);
        // Ritmo del titileo: escala con la velocidad; interpolación continua entre pasos.
        let tl = tr * self.vel * 3.0;
        let (paso, fr) = (tl.floor() as i64, suave(tl - tl.floor()));
        let nc = cols as usize;
        for (iz, &z) in self.zs.iter().enumerate() {
            let y0 = self.hy + CAMARA * self.foco / z;
            // Altura proyectada de cada columna en esta profundidad.
            let por_celda = z / self.foco;
            let x = (0.5 - self.cx) * por_celda;
            self.ys.fill(y0);
            for o in &self.olas {
                let fase = o.kx * x + o.kz * z + o.w * t + o.fase;
                sumar_onda(&mut self.ys, -o.amp / por_celda, fase, o.kx * por_celda);
            }
            let cerca = 1.0 - iz as f64 / (self.zs.len() - 1) as f64;
            for fx in 0..nc {
                let y = self.ys[fx];
                let fila = y.round();
                if fila < 0.0 || fila >= self.tope[fx] {
                    continue;
                }
                self.tope[fx] = self.tope[fx].min(fila);
                let ya = self.ys[fx.saturating_sub(1)];
                let yb = self.ys[(fx + 1).min(nc - 1)];
                let pend = (yb - ya) * 0.5;
                let curv = (ya + yb - 2.0 * y) * self.esc;
                let mut ch = if curv > 0.4 {
                    b'^'
                } else if pend < -0.3 {
                    b'/'
                } else if pend > 0.3 {
                    b'\\'
                } else if pend.abs() < 0.1 {
                    b'_'
                } else if pend < 0.0 {
                    b'~'
                } else {
                    b'-'
                };
                let mut f = 0.18 + 0.5 * cerca * cerca + if curv > 0.4 { 0.18 } else { 0.0 };
                // Reflejo de la luna: columna de brillos que titilan.
                if self.luna {
                    let ancho = 1.5 * self.esc + 0.05 * (fila - self.hy).max(0.0);
                    if ((fx as f64 + 0.5) - self.lx).abs() < ancho {
                        let h =
                            |k: i64| unitario(hash(self.semilla, fx as i64, fila as i64, paso + k));
                        let g = h(0) + (h(1) - h(0)) * fr;
                        let b = ((g - 0.4) / 0.6).clamp(0.0, 1.0);
                        if b * 0.95 > f {
                            f = b * 0.95;
                            ch = match (fx + fila as usize) % 3 {
                                0 => b'-',
                                1 => b'~',
                                _ => b'=',
                            };
                        }
                    }
                }
                let nivel = 1 + (f.clamp(0.0, 1.0) * (NIVELES - 1) as f64).round() as u8;
                rej.set(fx as i32, fila as i32, ch, nivel.min(NIVELES));
            }
        }
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen() -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        nuevo(&toml::Table::new(), &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen(), gen());
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        assert_eq!(ra.celdas[0].1, 0);
    }

    #[test]
    fn sin_saltos_entre_ticks() {
        let mut g = gen();
        let (mut a, mut b) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in (0..600).step_by(37) {
            g.calcular(j, &mut a);
            g.calcular(j + 1, &mut b);
            let cambian = a
                .celdas
                .iter()
                .zip(&b.celdas)
                .filter(|(x, y)| x != y)
                .count();
            assert!(cambian < a.celdas.len() / 4, "j={j}: cambian {cambian}");
        }
    }

    #[test]
    fn sin_panico_en_limites() {
        for (c, f) in [(1, 1), (400, 225), (7, 300)] {
            let ctx = ComunCtx {
                cols: c,
                filas: f,
                semilla: 1,
                fps: 60,
            };
            for src in [
                "",
                "horizonte = 0.9\nvelocidad = 10.0\naltura = 0.25\nluna = false",
            ] {
                let p: toml::Table = src.parse().unwrap();
                let mut g = nuevo(&p, &ctx, &mut Vec::new());
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 1_000_000_000] {
                    g.calcular(j, &mut r);
                }
            }
        }
    }
}
