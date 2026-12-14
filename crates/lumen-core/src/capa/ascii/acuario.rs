//! Modo `acuario`: peces 3D sombreados (z-buffer, normales y la rampa del
//! toro) que nadan con una onda lateral cabeza→cola por trayectorias cerradas
//! en 3D, un banco que sigue a un líder, rayos de luz, arena con relieve,
//! algas y burbujas. Todo es función pura del tick: sin estado, así que
//! nada aparece, desaparece ni salta de golpe.

use super::{
    bool_param, entero_rango, hash, num_rango, unitario, ComunCtx, Generador, Rejilla, NIVELES,
};
use std::f64::consts::{PI, TAU};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "peces",
    "banco",
    "burbujas",
    "algas",
    "rayos",
    "velocidad",
    "suelo",
];

/// Rampa del toro: de tenue a brillante.
const RAMPA: &[u8] = b".,-~:;=!*#$@";

/// Estilo de sombreado. Con `suave`, f = 0.5 + 0.5·luz (el vientre baja a la
/// parte tenue de la rampa); si no, f = base + gan·luz. Se suma un brillo
/// especular `espec` y bajo `umbral` la celda queda vacía.
struct Est {
    suave: bool,
    base: f64,
    gan: f64,
    espec: f64,
    umbral: f64,
    lo: usize,
    cap: usize,
}
const EST_PEZ: Est = Est {
    suave: true,
    base: 0.0,
    gan: 1.0,
    espec: 0.35,
    umbral: 0.14,
    lo: 2,
    cap: 8,
};

type V = [f64; 3];

fn suma(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn resta(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cruz(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V) -> V {
    let l = dot(a, a).sqrt();
    if l < 1e-12 {
        [1.0, 0.0, 0.0]
    } else {
        mul(a, 1.0 / l)
    }
}

/// Luz desde arriba y delante de la cámara (la cámara mira hacia +z).
const LUZ: V = [0.30, 0.80, -0.52];

/// Trayectoria cerrada: suma de senos con armónicos enteros de θ y un
/// alabeo de θ que acelera y frena de forma suave.
struct Ruta {
    w: f64,
    m: f64,
    r: f64,
    ph: f64,
    cen: V,
    ax: [f64; 2],
    px: [f64; 2],
    ay: [f64; 2],
    py: [f64; 2],
    az: [f64; 2],
    pz: [f64; 2],
}

impl Ruta {
    fn theta(&self, t: f64) -> f64 {
        self.w * t + self.m * (self.r * self.w * t + self.ph).sin()
    }
    /// Tiempo alabeado (para la fase de la cola: bate más rápido al acelerar).
    fn tau(&self, t: f64) -> f64 {
        self.theta(t) / self.w
    }
    fn pos(&self, t: f64) -> V {
        let th = self.theta(t);
        [
            self.cen[0]
                + self.ax[0] * (th + self.px[0]).sin()
                + self.ax[1] * (2.0 * th + self.px[1]).sin(),
            self.cen[1]
                + self.ay[0] * (2.0 * th + self.py[0]).sin()
                + self.ay[1] * (3.0 * th + self.py[1]).sin(),
            self.cen[2]
                + self.az[0] * (th + self.pz[0]).sin()
                + self.az[1] * (2.0 * th + self.pz[1]).sin(),
        ]
    }
}

/// Marco local de un pez: p (posición), f (proa), u (arriba), s (costado).
#[derive(Clone, Copy)]
struct Pose {
    p: V,
    f: V,
    u: V,
    s: V,
}

impl Pose {
    fn desde(p: V, f: V) -> Pose {
        let f = norm(f);
        let mut s = cruz(f, [0.0, 1.0, 0.0]);
        if dot(s, s) < 1e-9 {
            s = [0.0, 0.0, 1.0];
        }
        let s = norm(s);
        let u = norm(cruz(s, f));
        Pose { p, f, u, s }
    }
    fn mundo(&self, l: V) -> V {
        suma(self.p, self.dir(l))
    }
    fn dir(&self, l: V) -> V {
        suma(
            suma(mul(self.f, l[0]), mul(self.u, l[1])),
            mul(self.s, l[2]),
        )
    }
}

struct Pez {
    ruta: Ruta,
    l: f64,
    /// Frecuencia de aleteo (Hz) y fase inicial.
    beat: f64,
    f0: f64,
}

struct Miembro {
    /// (atrás, lateral, vertical) respecto al líder.
    off: V,
    fase: f64,
}

struct Banco {
    lider: Ruta,
    miembros: Vec<Miembro>,
}

struct Alga {
    x: f64,
    z: f64,
    alto: f64,
    amp: f64,
    fase: f64,
}

struct Fuente {
    x: f64,
    z: f64,
    periodo: f64,
    desfase: f64,
    fase: f64,
}

/// Soporte de dibujo: z-buffer y proyección en perspectiva.
struct Lienzo {
    cols: i32,
    filas: i32,
    fondo: i32,
    esc: f64,
    k: f64,
    zmax: f64,
    xc: f64,
    yc: f64,
    zbuf: Vec<f32>,
}

impl Lienzo {
    fn escala(&self, z: f64) -> f64 {
        let d = self.k + z;
        if d <= 1e-6 {
            0.0
        } else {
            self.k / d
        }
    }

    /// Nivel atenuado por la profundidad (más lejos, más tenue).
    fn atenuar(&self, nivel: f64, z: f64) -> u8 {
        let zn = (z / self.zmax).clamp(0.0, 1.0);
        (nivel * (1.0 - 0.45 * zn))
            .round()
            .clamp(1.0, NIVELES as f64) as u8
    }

    fn put(&mut self, rej: &mut Rejilla, cx: i32, cy: i32, z: f64, ch: u8, nivel: u8) {
        if cx < 0 || cy < 0 || cx >= self.cols || cy > self.fondo || cy >= self.filas {
            return;
        }
        let i = (cy * self.cols + cx) as usize;
        if (z as f32) < self.zbuf[i] {
            self.zbuf[i] = z as f32;
            rej.set(cx, cy, ch, nivel);
        }
    }

    /// Proyección a pantalla (columna, fila) con la escala de perspectiva.
    fn proy(&self, w: V) -> Option<(f64, f64)> {
        let sc = self.escala(w[2]);
        if sc <= 0.0 {
            return None;
        }
        Some((self.xc + w[0] * sc, self.yc - w[1] * sc))
    }

    /// Escribe en la celda que cubre el punto de mundo `w`.
    fn put_w(&mut self, rej: &mut Rejilla, w: V, bias: f64, ch: u8, nivel: u8) {
        if let Some((fx, fy)) = self.proy(w) {
            let (fx, fy) = (fx.floor(), fy.floor());
            if fx >= 0.0 && fy >= 0.0 && fx < self.cols as f64 && fy <= self.fondo as f64 {
                self.put(rej, fx as i32, fy as i32, w[2] - bias, ch, nivel);
            }
        }
    }

    /// Trazo continuo entre dos puntos de mundo (DDA por celdas: una celda
    /// por fila o por columna según el eje mayor) con el carácter según la
    /// pendiente de todo el trazo.
    fn trazo(&mut self, rej: &mut Rejilla, a: V, b: V, nivel: f64, bias: f64) {
        let (Some(pa), Some(pb)) = (self.proy(a), self.proy(b)) else {
            return;
        };
        let (dx, dy) = (pb.0 - pa.0, pb.1 - pa.1);
        let ch = if dx.abs() * 2.4 < dy.abs() {
            b'|'
        } else if dy.abs() * 2.4 < dx.abs() {
            b'-'
        } else if dx * dy > 0.0 {
            b'\\'
        } else {
            b'/'
        };
        let lim = 1e6;
        if pa.0.abs() > lim || pa.1.abs() > lim || pb.0.abs() > lim || pb.1.abs() > lim {
            return;
        }
        let (ax, ay) = (pa.0.floor() as i64, pa.1.floor() as i64);
        let (bx, by) = (pb.0.floor() as i64, pb.1.floor() as i64);
        let n = (bx - ax).abs().max((by - ay).abs()).min(2000);
        for i in 0..=n {
            let u = if n == 0 { 0.0 } else { i as f64 / n as f64 };
            let cx = ax + ((bx - ax) as f64 * u).round() as i64;
            let cy = ay + ((by - ay) as f64 * u).round() as i64;
            let z = a[2] * (1.0 - u) + b[2] * u;
            let nv = self.atenuar(nivel, z);
            if (0..self.cols as i64).contains(&cx) && (0..self.filas as i64).contains(&cy) {
                self.put(rej, cx as i32, cy as i32, z - bias, ch, nv);
            }
        }
    }

    /// Punto de una superficie sombreada (mundo, normal) con z-buffer.
    fn plot(&mut self, rej: &mut Rejilla, w: V, n: V, est: &Est) {
        let Some((fx, fy)) = self.proy(w) else {
            return;
        };
        let (fx, fy) = (fx.floor(), fy.floor());
        if !(fx >= 0.0 && fy >= 0.0 && fx < self.cols as f64 && fy <= self.fondo as f64) {
            return;
        }
        // Superficies cerradas: se descartan las caras que miran al fondo.
        let nn = norm(n);
        if nn[2] > 0.0 {
            return;
        }
        let l = dot(nn, LUZ);
        let mut f = if est.suave {
            0.5 + 0.5 * l
        } else {
            est.base + est.gan * l.max(0.0)
        };
        if est.espec > 0.0 {
            let h = norm(suma(LUZ, [0.0, 0.0, -1.0]));
            f += est.espec * dot(nn, h).max(0.0).powi(18);
        }
        if f < est.umbral {
            return;
        }
        let nr = RAMPA.len();
        let t = ((f - est.umbral) / (1.0 - est.umbral)).clamp(0.0, 1.0);
        let idx = ((t * nr as f64) as usize).min(nr - 1);
        let nivel = est.lo + idx * (est.cap - est.lo) / (nr - 1);
        let nv = self.atenuar(nivel as f64, w[2]).min(est.cap as u8);
        self.put(rej, fx as i32, fy as i32, w[2], RAMPA[idx], nv);
    }
}

struct Acuario {
    fps: u32,
    vel: f64,
    burbujas: bool,
    rayos: bool,
    lienzo: Lienzo,
    peces: Vec<Pez>,
    banco: Banco,
    algas: Vec<Alga>,
    fuentes: Vec<Fuente>,
}

fn ur(s: u64, a: i64, b: i64) -> f64 {
    unitario(hash(s, a, b, 0))
}

/// Parámetros de una trayectoria: periodo (s), amplitud X, centro (x, u, z),
/// amplitud Z y amplitud vertical.
struct Zona {
    periodo: f64,
    ax: f64,
    cen: V,
    az: f64,
    ay: f64,
    /// Fase de la órbita en X (separa a los peces entre sí).
    fase: f64,
}

fn nueva_ruta(s: u64, id: i64, z: &Zona) -> Ruta {
    let h = |k: i64| ur(s, id, k);
    let signo = if h(1) < 0.5 { -1.0 } else { 1.0 };
    let px0 = z.fase;
    Ruta {
        w: signo * TAU / z.periodo,
        m: 0.10 + 0.06 * h(5),
        r: 1.6 + 0.9 * h(6),
        ph: TAU * h(7),
        cen: z.cen,
        ax: [z.ax, 0.012 * z.ax * h(11)],
        px: [px0, TAU * h(13)],
        ay: [z.ay, 0.3 * z.ay * h(15)],
        py: [TAU * h(16), TAU * h(17)],
        az: [z.az, 0.0],
        pz: [px0 + PI * 0.5 + 0.2 * (h(18) - 0.5), TAU * h(19)],
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    Box::new(Acuario::construir(p, ctx, avisos))
}

impl Acuario {
    fn construir(p: &toml::Table, ctx: &ComunCtx, avisos: &mut Vec<String>) -> Acuario {
        let n_peces = entero_rango(p, "peces", 5, 0, 40, avisos);
        let n_banco = entero_rango(p, "banco", 12, 0, 40, avisos);
        let n_algas = entero_rango(p, "algas", 7, 0, 40, avisos);
        let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
        let burbujas = bool_param(p, "burbujas", true, avisos);
        let rayos = bool_param(p, "rayos", false, avisos);
        let suelo = num_rango(p, "suelo", 0.88, 0.5, 1.0, avisos);
        let cols = ctx.cols.max(1);
        let filas = ctx.filas.max(1);
        let fondo = (((suelo * filas as f64).round() as i32) - 1)
            .min(filas - 1)
            .max(0);
        let esc = (filas as f64 / 68.0).max(0.01);
        let s = ctx.semilla;
        let ancho = cols as f64;
        let ff = fondo as f64;
        let lienzo = Lienzo {
            cols,
            filas,
            fondo,
            esc,
            k: 100.0 * esc,
            zmax: 90.0 * esc,
            xc: ancho * 0.5,
            yc: ff * 0.5,
            zbuf: vec![f32::INFINITY; (cols * filas) as usize],
        };

        // Cada pez tiene su carril (fila de pantalla) y su plano de profundidad;
        // el protagonista va al centro y los demás se reparten arriba y abajo.
        const CARRIL: [f64; 5] = [0.50, 0.28, 0.82, 0.17, 0.67];
        let peces = (0..n_peces)
            .map(|i| {
                let h = |k: i64| ur(s, 100 + i, k);
                // 0 = protagonista, 1 = mediano, 2 = pequeño.
                let tipo = match i {
                    0 => 0,
                    1 | 2 => 1,
                    _ if i % 2 == 1 => 1,
                    _ => 2,
                };
                let (l, zc, per, ax, beat) = match tipo {
                    0 => (
                        41.0 + 3.0 * h(1),
                        6.0,
                        44.0 + 6.0 * h(2),
                        0.30,
                        0.7 + 0.1 * h(3),
                    ),
                    1 => (
                        24.0 + 3.0 * h(1),
                        18.0,
                        32.0 + 6.0 * h(2),
                        0.33,
                        0.9 + 0.2 * h(3),
                    ),
                    _ => (
                        14.0 + 2.0 * h(1),
                        30.0 + 6.0 * h(4),
                        26.0 + 6.0 * h(2),
                        0.35,
                        1.3 + 0.3 * h(3),
                    ),
                };
                let (l, zc) = (l * esc, zc * esc);
                let az = (0.15 + 0.04 * h(6)) * 60.0 * esc;
                let cz = az + zc;
                let frac = if (i as usize) < CARRIL.len() {
                    CARRIL[i as usize]
                } else {
                    0.1 + 0.8 * (i as f64 * 0.618_034 + 0.13).fract()
                };
                // Extensión vertical aproximada (cuerpo, dorsal, cabeceo y vaivén) para
                // que el pez nunca toque la superficie ni la arena.
                let ext = 0.32 * l * lienzo.escala(cz) + 0.03 * ff + 2.0;
                let fila = (ff * frac).clamp(3.0 + ext, (ff - 1.0 - ext).max(3.0 + ext));
                let u = (lienzo.yc - fila) / lienzo.escala(cz);
                let zona = Zona {
                    periodo: per,
                    ax: ax * ancho,
                    cen: [(h(8) - 0.5) * 0.06 * ancho, u, cz],
                    az,
                    ay: 0.02 * ff * (0.5 + h(9)),
                    fase: TAU * (i as f64 * 0.382 + 0.1 * h(12)).fract(),
                };
                Pez {
                    ruta: nueva_ruta(s, 100 + i, &zona),
                    l,
                    beat,
                    f0: TAU * h(4),
                }
            })
            .collect();

        let miembros = (0..n_banco)
            .map(|i| {
                let h = |k: i64| ur(s, 500 + i, k);
                let off = if i == 0 {
                    [0.0; 3]
                } else {
                    [
                        -(2.0 + 6.0 * h(1)) * esc,
                        (h(2) - 0.5) * 9.0 * esc,
                        (h(3) - 0.5) * 6.0 * esc,
                    ]
                };
                Miembro {
                    off,
                    fase: TAU * h(4),
                }
            })
            .collect();
        let zl = 40.0 * esc;
        let az_l = 0.28 * 60.0 * esc;
        let cz_l = az_l + zl;
        let zona_l = Zona {
            periodo: 46.0,
            ax: 0.33 * ancho,
            cen: [0.0, (lienzo.yc - ff * 0.42) / lienzo.escala(cz_l), cz_l],
            az: az_l,
            ay: 0.10 * ff,
            fase: 1.3,
        };
        let banco = Banco {
            lider: nueva_ruta(s, 900, &zona_l),
            miembros,
        };

        let algas = (0..n_algas)
            .map(|i| {
                let h = |k: i64| ur(s, 300 + i, k);
                let z = (4.0 + 66.0 * h(1)) * esc;
                Alga {
                    x: h(2) * ancho,
                    z,
                    alto: (8.0 + 10.0 * h(3)) * esc * (1.25 - 0.5 * z / (90.0 * esc)),
                    amp: (2.5 + 2.0 * h(4)) * esc,
                    fase: TAU * h(5),
                }
            })
            .collect();

        let fuentes = (0..5 * 4)
            .map(|i| {
                let f = i / 4;
                let h = |k: i64| ur(s, 400 + i, k);
                Fuente {
                    x: ur(s, 450 + f, 1) * ancho,
                    z: (8.0 + 42.0 * ur(s, 450 + f, 2)) * esc,
                    periodo: 8.0 + 6.0 * h(1),
                    desfase: h(2),
                    fase: TAU * h(3),
                }
            })
            .collect();

        Acuario {
            fps: ctx.fps.max(1),
            vel,
            burbujas,
            rayos,
            lienzo,
            peces,
            banco,
            algas,
            fuentes,
        }
    }

    fn tiempo(&self, j: i64) -> f64 {
        j as f64 / self.fps as f64 * self.vel
    }

    fn pose_ruta(r: &Ruta, t: f64) -> Pose {
        let h = 0.2;
        let mut f = resta(r.pos(t + h), r.pos(t - h));
        f[1] *= 0.25;
        Pose::desde(r.pos(t), f)
    }

    fn pos_banco(&self, i: usize, t: f64) -> V {
        let b = &self.banco;
        let m = &b.miembros[i];
        let lp = Self::pose_ruta(&b.lider, t);
        let sep = 1.0 + 0.45 * (0.45 * t + 1.0).sin();
        let o = [
            m.off[0] * (1.0 + 0.25 * (0.7 * t + m.fase).sin()),
            m.off[2] * sep + 0.8 * self.lienzo.esc * (1.3 * t + m.fase).sin(),
            m.off[1] * sep,
        ];
        suma(lp.p, lp.dir(o))
    }

    fn pose_banco(&self, i: usize, t: f64) -> Pose {
        let h = 0.2;
        let mut f = resta(self.pos_banco(i, t + h), self.pos_banco(i, t - h));
        f[1] *= 0.25;
        Pose::desde(self.pos_banco(i, t), f)
    }

    /// Proas (vectores unitarios) de todos los peces en el tick j.
    #[cfg(test)]
    fn proas(&self, j: i64) -> Vec<V> {
        let t = self.tiempo(j);
        let mut v: Vec<V> = self
            .peces
            .iter()
            .map(|p| Self::pose_ruta(&p.ruta, t).f)
            .collect();
        for i in 0..self.banco.miembros.len() {
            v.push(self.pose_banco(i, t).f);
        }
        v
    }

    /// Relieve de la arena en filas (0..~1.8).
    fn arena_alto(&self, x: f64) -> f64 {
        let xs = x / self.lienzo.esc;
        0.9 + 0.5 * (xs * 0.07 + 1.0).sin() + 0.35 * (xs * 0.19 + 2.0).sin()
    }

    /// Tres haces diagonales de pocos caracteres tenues (nivel 1).
    fn dibujar_rayos(&mut self, rej: &mut Rejilla, t: f64) {
        let (cols, fondo) = (self.lienzo.cols, self.lienzo.fondo);
        let e = self.lienzo.esc;
        let z = self.lienzo.zmax * 6.0;
        for b in 0..3 {
            let bf = b as f64;
            let x0 = (bf + 0.5) / 3.0 * cols as f64 - 0.25 * fondo as f64
                + 0.08 * cols as f64 * (0.045 * t + bf * 2.1).sin();
            let pend = 0.42 + 0.05 * bf;
            let paso = ((3.0 * e).round() as usize).max(1);
            for y in (1..(fondo - 3).max(1)).step_by(paso) {
                let yf = y as f64;
                if (0.35 * yf / e - 0.25 * t + 2.0 * bf).sin() < -0.2 {
                    continue;
                }
                let x = (x0 + pend * yf).round() as i32;
                self.lienzo.put(rej, x, y, z, b':', 1);
                self.lienzo.put(rej, x + 1, y, z, b'.', 1);
            }
        }
    }

    /// Una sola línea ondulada tenue en la fila superior.
    fn dibujar_superficie(&mut self, rej: &mut Rejilla, t: f64) {
        let e = self.lienzo.esc;
        for x in 0..self.lienzo.cols {
            let a = (0.30 * x as f64 / e - 0.9 * t).sin();
            let (ch, nv) = if a > 0.35 {
                (b'~', 2)
            } else if a > -0.35 {
                (b'-', 1)
            } else {
                (b'_', 1)
            };
            self.lienzo.put(rej, x, 0, self.lienzo.zmax * 5.0, ch, nv);
        }
    }

    /// Franja fina de arena (1-2 filas) con destellos suaves.
    fn dibujar_arena(&mut self, rej: &mut Rejilla, t: f64) {
        let (cols, fondo) = (self.lienzo.cols, self.lienzo.fondo);
        let e = self.lienzo.esc;
        let zs = self.lienzo.zmax * 1.2;
        for x in 0..cols {
            let xf = x as f64;
            let top = fondo - (self.arena_alto(xf) > 1.05) as i32;
            let caus = (xf / e * 0.42 + 1.1 * (t * 0.5).sin() + t * 0.8).sin()
                * (xf / e * 0.31 - t * 0.6).sin();
            for y in top.max(0)..=fondo {
                let (ch, nv) = if y == top {
                    (if caus > 0.6 { b'-' } else { b'_' }, 2)
                } else {
                    (b'.', 1)
                };
                self.lienzo.put(rej, x, y, zs, ch, nv);
            }
        }
    }

    fn dibujar_algas(&mut self, rej: &mut Rejilla, t: f64) {
        let fondo = self.lienzo.fondo;
        for a in &self.algas {
            let sc = self.lienzo.escala(a.z);
            let alto = (a.alto * sc.max(0.3)).max(2.0);
            let nrow = alto as i32;
            let base = fondo - (self.arena_alto(a.x) * 0.6).round() as i32;
            let nivel_b = 4.0;
            let off = |s: f64| {
                a.amp * s.powf(1.3) * (TAU * 1.1 * s - 1.4 * t + a.fase).sin()
                    + 0.5 * a.amp * s * s * (0.5 * t + a.fase * 2.0).sin()
            };
            for r in 0..nrow {
                let s = r as f64 / alto;
                let x = a.x + off(s);
                let dx = off(((r + 1) as f64) / alto) - off(s);
                let y = base - r;
                let ch = if dx > 0.35 {
                    b'/'
                } else if dx < -0.35 {
                    b'\\'
                } else if (r / 2) % 2 == 0 {
                    b'('
                } else {
                    b')'
                };
                let nv = self.lienzo.atenuar(nivel_b, a.z);
                let cx = x.round() as i32;
                self.lienzo.put(rej, cx, y, a.z, ch, nv);
                if r % 3 == 2 && r + 1 < nrow {
                    let lado = if (r / 3) % 2 == 0 { -1 } else { 1 };
                    let ll = 1 + (2.4 * (PI * s).sin()).round() as i32;
                    for m in 1..=ll {
                        let w = (0.8 * (1.7 * t + a.fase + m as f64).sin()).round() as i32;
                        let c = if m == ll { b',' } else { b'~' };
                        self.lienzo.put(
                            rej,
                            cx + lado * m,
                            y + w - (m > 1) as i32,
                            a.z,
                            c,
                            nv.saturating_sub(1).max(1),
                        );
                    }
                }
            }
        }
    }

    fn dibujar_burbujas(&mut self, rej: &mut Rejilla, t: f64) {
        let fondo = self.lienzo.fondo as f64;
        for f in &self.fuentes {
            let p = (t / f.periodo + f.desfase).fract();
            let y = fondo - p * (fondo + 4.0);
            let x = f.x + (1.8 * self.lienzo.esc) * (TAU * 3.0 * p + f.fase).sin() * (0.4 + p);
            let ch = if p < 0.25 {
                b'.'
            } else if p < 0.55 {
                b'o'
            } else {
                b'O'
            };
            let base = 6.0;
            let nivel = 1.0 + (p / 0.15).min(1.0) * (base - 1.0);
            let nv = self.lienzo.atenuar(nivel, f.z);
            self.lienzo
                .put(rej, x.round() as i32, y.round() as i32, f.z, ch, nv);
        }
    }

    /// Perfil del cuerpo: (radio relativo, derivada) en s ∈ [0, 1] de hocico a pedúnculo.
    fn perfil(s: f64) -> (f64, f64) {
        if s < 0.3 {
            let q = s / 0.3;
            let f = (q * (2.0 - q)).sqrt().max(1e-3);
            (f, (1.0 - q) / (f * 0.3))
        } else {
            let g = (s - 0.3) / 0.7;
            (1.0 - 0.8 * g.powf(1.4), -0.8 * 1.4 * g.powf(0.4) / 0.7)
        }
    }

    fn dibujar_pez(&mut self, rej: &mut Rejilla, pose: &Pose, l: f64, psi: f64) {
        let lb = 0.78 * l;
        let x0 = 0.5 * l;
        let r_max = 0.155 * l;
        let (ay, az) = (1.0, 0.62);
        let lt = 0.21 * l;
        let ht = 0.17 * l;
        let x_ped = x0 - lb;
        let a_on = 0.085 * l;
        let k_onda = TAU * 0.85;
        let e = self.lienzo.esc;
        // (desplazamiento lateral, derivada respecto a s) de la onda.
        let onda = |s: f64| -> (f64, f64) {
            let env = 0.10 + s * s;
            let ph = k_onda * s - psi;
            (
                a_on * env * ph.sin(),
                a_on * (2.0 * s * ph.sin() + env * k_onda * ph.cos()),
            )
        };
        let sc = self.lienzo.escala(pose.p[2]);
        if sc <= 0.0 {
            return;
        }
        let ns = ((lb * sc / 0.5).ceil() as usize).clamp(6, 200);
        let na = ((TAU * 0.85 * r_max * sc / 0.55).ceil() as usize).clamp(8, 80);
        for i in 0..ns {
            let s = (i as f64 + 0.5) / ns as f64;
            let (f, fp) = Self::perfil(s);
            let x = x0 - lb * s;
            let r = r_max * f;
            let nx0 = r_max * fp / lb;
            let (dz, dds) = onda(s);
            let dzdx = -dds / lb * 0.35;
            for j in 0..na {
                let a = TAU * (j as f64 + 0.5) / na as f64;
                let (sa, ca) = a.sin_cos();
                let lp = [x, r * ay * ca, r * az * sa + dz];
                let ln = [nx0 - dzdx * (sa / az), ca / ay, sa / az];
                self.lienzo
                    .plot(rej, pose.mundo(lp), pose.dir(ln), &EST_PEZ);
            }
        }
        // Posición local con la onda aplicada (x, y) -> mundo.
        let lp = |x: f64, y: f64| -> V {
            let s = ((x0 - x) / lb).max(0.0);
            pose.mundo([x, y, onda(s).0])
        };
        let bias = -0.1 * e;
        let nivel_aleta = 5.0;
        // Un solo trazo por arista, con la onda aplicada a los extremos.
        let linea = |sl: &mut Lienzo, rej: &mut Rejilla, a: (f64, f64), b: (f64, f64), nv: f64| {
            sl.trazo(rej, lp(a.0, a.1), lp(b.0, b.1), nv, bias);
        };
        // Cola en horquilla: raíz, borde de fuga y dos radios.
        let ped = (x_ped, 0.0);
        let borde =
            |v: f64| -> (f64, f64) { (x_ped - lt * (0.5 + 0.5 * v.abs().powf(1.2)), v * ht) };
        let (b1, b4) = (borde(1.0), borde(-1.0));
        linea(&mut self.lienzo, rej, ped, b1, nivel_aleta);
        linea(&mut self.lienzo, rej, ped, b4, nivel_aleta);

        // Aleta dorsal: triángulo con un radio.
        let top = |s: f64| r_max * Self::perfil(s).0 * ay * 0.97;
        let hd = 0.13 * l;
        let d0 = (x0 - lb * 0.30, top(0.30));
        let d1 = (x0 - lb * 0.62, top(0.62));
        let apex = (x0 - lb * 0.40 - 0.08 * l, top(0.40) + hd);
        linea(&mut self.lienzo, rej, d0, apex, nivel_aleta);
        linea(&mut self.lienzo, rej, apex, d1, nivel_aleta);
        // Ojo: una sola celda en el lado visible.
        if r_max * sc > 1.4 {
            let (fe, _) = Self::perfil(0.17);
            for sg in [-1.0, 1.0] {
                let ez = sg * r_max * fe * az * 0.97;
                let lw = pose.mundo([x0 - lb * 0.17, r_max * fe * 0.22, ez]);
                let nrm = pose.dir([0.0, 0.0, sg]);
                if nrm[2] < -0.25 {
                    let nv = self.lienzo.atenuar(NIVELES as f64, lw[2]);
                    self.lienzo.put_w(rej, lw, 0.8 * e, b'o', nv);
                }
            }
        }
    }

    /// Pececitos de 2 caracteres orientados según su rumbo en pantalla.
    fn dibujar_banco(&mut self, rej: &mut Rejilla, t: f64) {
        const DIRS: [(i32, i32); 8] = [
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
            (0, -1),
            (1, -1),
        ];
        for i in 0..self.banco.miembros.len() {
            let pose = self.pose_banco(i, t);
            let w = pose.p;
            let ahead = suma(w, mul(pose.f, 2.0 * self.lienzo.esc));
            let (Some(a), Some(b)) = (self.lienzo.proy(w), self.lienzo.proy(ahead)) else {
                continue;
            };
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let k = if dx.hypot(dy) < 0.05 {
                if pose.f[0] >= 0.0 {
                    0
                } else {
                    4
                }
            } else {
                (dy.atan2(dx) / (PI / 4.0)).round().rem_euclid(8.0) as usize % 8
            };
            let (ddx, ddy) = DIRS[k];
            let cabeza = match (ddx, ddy) {
                (0, 1) => b'v',
                (0, -1) => b'^',
                (x, _) if x > 0 => b'>',
                _ => b'<',
            };
            let cola = match (ddx, ddy) {
                (_, 0) => b'-',
                (0, _) => b'|',
                (x, y) if x * y > 0 => b'\\',
                _ => b'/',
            };
            let (cx, cy) = (a.0.floor() as i32, a.1.floor() as i32);
            let nv = self.lienzo.atenuar(3.0, w[2]);
            self.lienzo.put(rej, cx, cy, w[2], cabeza, nv);
            self.lienzo.put(
                rej,
                cx - ddx,
                cy - ddy,
                w[2] + 0.1,
                cola,
                nv.saturating_sub(1).max(1),
            );
        }
    }
}

impl Generador for Acuario {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let n = (rej.cols * rej.filas) as usize;
        if self.lienzo.zbuf.len() != n
            || rej.cols != self.lienzo.cols
            || rej.filas != self.lienzo.filas
        {
            self.lienzo.cols = rej.cols.max(1);
            self.lienzo.filas = rej.filas.max(1);
            self.lienzo.fondo = self.lienzo.fondo.min(self.lienzo.filas - 1);
            self.lienzo.zbuf = vec![f32::INFINITY; n.max(1)];
        }
        rej.limpiar();
        self.lienzo.zbuf.fill(f32::INFINITY);
        let t = self.tiempo(j);
        if self.rayos {
            self.dibujar_rayos(rej, t);
        }
        self.dibujar_superficie(rej, t);
        self.dibujar_arena(rej, t);
        self.dibujar_algas(rej, t);
        for i in 0..self.peces.len() {
            let (pose, l, psi) = {
                let p = &self.peces[i];
                (
                    Self::pose_ruta(&p.ruta, t),
                    p.l,
                    TAU * p.beat * p.ruta.tau(t) + p.f0,
                )
            };
            self.dibujar_pez(rej, &pose, l, psi);
        }
        self.dibujar_banco(rej, t);
        if self.burbujas {
            self.dibujar_burbujas(rej, t);
        }
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(extra: &str) -> Box<dyn Generador> {
        gen_dim(120, 68, extra)
    }

    fn gen_dim(c: i32, f: i32, extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: c,
            filas: f,
            semilla: 7,
            fps: 15,
        };
        let t: toml::Table = extra.parse().unwrap();
        nuevo(&t, &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_suave() {
        let (mut a, mut b) = (gen_con(""), gen_con(""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(
            vis > 300 && vis < ra.celdas.len() * 6 / 10,
            "visibles: {vis}"
        );
        let mut prev = ra.celdas.clone();
        let mut peor = 0;
        for j in 31..90 {
            a.calcular(j, &mut ra);
            let cambian = ra.celdas.iter().zip(&prev).filter(|(x, y)| x != y).count();
            peor = peor.max(cambian);
            prev = ra.celdas.clone();
        }
        assert!(peor * 100 < vis * 45, "cambian {peor} de {vis}");
    }

    #[test]
    fn por_debajo_del_suelo_queda_vacio() {
        let mut g = gen_con("");
        let mut r = Rejilla::nueva(120, 68);
        for j in [0, 9, 60, 200, 1000] {
            g.calcular(j, &mut r);
            // suelo = 0.88 → arena en la fila 59.
            assert!(r.celdas[60 * 120..].iter().all(|c| c.1 == 0));
            assert!(r.celdas[..60 * 120].iter().any(|c| c.1 >= 5));
        }
    }

    #[test]
    fn orientacion_sin_saltos() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let a = Acuario::construir(&toml::Table::new(), &ctx, &mut Vec::new());
        let mut prev = a.proas(0);
        let mut max_ang: f64 = 0.0;
        for j in 1..2000 {
            let cur = a.proas(j);
            for (p, c) in prev.iter().zip(&cur) {
                max_ang = max_ang.max(dot(*p, *c).clamp(-1.0, 1.0).acos());
            }
            prev = cur;
        }
        assert!(max_ang < 0.2, "giro máximo por tick: {max_ang}");
    }

    #[test]
    fn peces_casi_nunca_se_solapan() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let a = Acuario::construir(&toml::Table::new(), &ctx, &mut Vec::new());
        let n = a.peces.len();
        let (mut total, mut cuenta) = (0.0, 0);
        for j in 0..300 {
            let t = a.tiempo(j * 4);
            let cajas: Vec<[f64; 4]> = a
                .peces
                .iter()
                .map(|p| {
                    let ps = Acuario::pose_ruta(&p.ruta, t);
                    let sc = a.lienzo.escala(ps.p[2]);
                    let (x, y) = a.lienzo.proy(ps.p).unwrap();
                    let hw = 0.55 * p.l * sc * (0.35 + 0.65 * ps.f[0].abs());
                    let hh = 0.22 * p.l * sc;
                    [x - hw, x + hw, y - hh, y + hh]
                })
                .collect();
            for i in 0..n {
                for k in i + 1..n {
                    let (c, d) = (cajas[i], cajas[k]);
                    let w = (c[1].min(d[1]) - c[0].max(d[0])).max(0.0);
                    let h = (c[3].min(d[3]) - c[2].max(d[2])).max(0.0);
                    let menor = ((c[1] - c[0]) * (c[3] - c[2])).min((d[1] - d[0]) * (d[3] - d[2]));
                    total += w * h / menor.max(1e-9);
                    cuenta += 1;
                }
            }
        }
        let medio = total / cuenta as f64;
        assert!(medio < 0.03, "solape medio de cajas: {medio}");
    }

    #[test]
    fn sin_panico_en_limites() {
        for (c, f) in [(1, 1), (3, 2), (400, 225), (120, 68)] {
            for extra in [
                "",
                "peces = 40\nbanco = 40\nalgas = 40\nsuelo = 0.5\nvelocidad = 10.0",
                "peces = 0\nbanco = 0\nalgas = 0\nsuelo = 1.0\nburbujas = false\nrayos = false",
            ] {
                let mut g = gen_dim(c, f, extra);
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 777, 1_000_000_000] {
                    g.calcular(j, &mut r);
                }
            }
        }
    }

    #[test]
    fn trazo_diagonal_pinta_una_celda_por_fila() {
        let mut l = Lienzo {
            cols: 20,
            filas: 20,
            fondo: 19,
            esc: 1.0,
            k: 100.0,
            zmax: 90.0,
            xc: 10.0,
            yc: 10.0,
            zbuf: vec![f32::INFINITY; 400],
        };
        let mut r = Rejilla::nueva(20, 20);
        l.trazo(&mut r, [-5.0, 5.0, 0.0], [5.0, -5.0, 0.0], 5.0, 0.0);
        assert_eq!(r.celdas.iter().filter(|c| c.1 > 0).count(), 11);
        let mut r = Rejilla::nueva(20, 20);
        l.zbuf.fill(f32::INFINITY);
        l.trazo(&mut r, [-5.0, 0.0, 0.0], [5.0, 3.0, 0.0], 5.0, 0.0);
        assert_eq!(r.celdas.iter().filter(|c| c.1 > 0).count(), 11);
    }

    #[test]
    fn peces_no_tocan_superficie_ni_arena() {
        let mut g = gen_con("banco = 0\nalgas = 0\nburbujas = false\nrayos = false");
        let mut r = Rejilla::nueva(120, 68);
        for j in 0..600 {
            g.calcular(j * 5, &mut r);
            // suelo = 0.88 → arena en las filas 58-59.
            for y in [1usize, 2] {
                assert!(
                    r.celdas[y * 120..(y + 1) * 120].iter().all(|c| c.1 == 0),
                    "j={}",
                    j * 5
                );
            }
            for y in [58usize, 59] {
                assert!(
                    r.celdas[y * 120..(y + 1) * 120]
                        .iter()
                        .all(|c| c.1 == 0 || matches!(c.0, b'_' | b'.' | b'-')),
                    "j={}",
                    j * 5
                );
            }
        }
    }

    #[test]
    fn anima_segun_velocidad() {
        assert!(gen_con("").anima());
        assert!(!gen_con("velocidad = 0.0").anima());
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con("");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("acuario: {:?} por tick", t0.elapsed() / 300);
    }
}
