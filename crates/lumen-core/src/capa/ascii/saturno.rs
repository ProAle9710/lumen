//! Modo `saturno`: planeta con anillos, inclinado y girando despacio. Esfera
//! con sombreado lambertiano (luz lateral, terminador suave) y bandas
//! horizontales suaves; anillos como disco plano con tres anillos y la
//! división de Cassini; oclusión por profundidad (el anillo pasa por delante
//! del planeta en la mitad delantera y queda tapado por detrás), sombra del
//! planeta sobre el anillo trasero y del anillo sobre el planeta; y unas
//! pocas lunas de una celda en órbita lenta. Las celdas son cuadradas.
//!
//! Cada celda tiene un único valor de luminancia que decide el carácter de
//! la rampa. Con vida suave: tormentas ovales y ondulaciones en longitud,
//! textura de anillos que gira por zonas (kepleriano), balanceo lento de la
//! vista y lunas ágiles. Función pura del tiempo, sin estado.

use super::{centro, num_rango, suave, texto_param, ComunCtx, Generador, Rejilla, NIVELES};
use crate::capa::entero_rango;
use std::f64::consts::{PI, TAU};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &[
    "radio",
    "centro",
    "velocidad",
    "inclinacion",
    "lunas",
    "rampa",
];

const RAMPA_SATURNO: &str = ".,-~:;=!*#$@";
/// Cabeceo hacia el espectador (rad): ≈22° de elevación sobre el plano de
/// los anillos (anillos como elipse ancha y plana).
const CABECEO: f64 = 0.38;
/// Radios interior y exterior del anillo (en radios planetarios).
const ANILLO_IN: f64 = 1.25;
const ANILLO_OUT: f64 = 2.3;
/// Luz (hacia la fuente; z hacia el espectador).
const LUZ: [f64; 3] = [-0.4, 0.3, 0.87];
/// Giro del planeta (rad por unidad de `ts`): cruza la cara en ~22 s.
const GIRO: f64 = 0.14;
/// Balanceo de la vista: periodo (unidades de `ts`), amplitud de la
/// inclinación lateral y del cabeceo (rad).
const BAL_PERIODO: f64 = 40.0;
const BAL_INCL: f64 = 8.0 * PI / 180.0;
const BAL_CAB: f64 = 3.0 * PI / 180.0;
/// Velocidad angular de la textura del anillo a ρ = 1 (rad por `ts`).
const GIRO_ANILLO: f64 = 0.3;
/// Velocidad orbital de la luna más interior (rad por `ts`, ≈17 s/órbita).
const GIRO_LUNA: f64 = 0.37;

type V3 = [f64; 3];

struct Luna {
    /// Radio orbital (radios planetarios), fase inicial, velocidad angular
    /// (rad/s) y seno/coseno de la inclinación de la órbita.
    orbita: f64,
    fase: f64,
    vel: f64,
    sinc: f64,
    cinc: f64,
}

struct Saturno {
    fps: u32,
    vel: f64,
    rampa: Vec<u8>,
    cx: f64,
    cy: f64,
    r: f64,
    /// Matriz vista → cuerpo.
    base: [V3; 3],
    /// Eje del planeta (normal del plano de los anillos) en la vista.
    eje: V3,
    /// Inclinación lateral base (rad).
    incl: f64,
    luz: V3,
    lunas: Vec<Luna>,
}

fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Densidad del anillo en el radio ρ (radios planetarios), 0..1: anillo C
/// tenue, B denso, división de Cassini (hueco) y anillo A.
fn densidad(rho: f64) -> f64 {
    let caja = |a: f64, b: f64, e: f64| {
        suave(((rho - a) / e).clamp(0.0, 1.0)) * suave(((b - rho) / e).clamp(0.0, 1.0))
    };
    // B más denso hacia fuera, A algo menos y algo más tenue hacia el borde.
    let b = 0.7 + 0.3 * ((rho - 1.5) / 0.46).clamp(0.0, 1.0);
    let a = 0.62 - 0.12 * ((rho - 2.05) / 0.25).clamp(0.0, 1.0);
    0.3 * caja(ANILLO_IN, 1.5, 0.05) + b * caja(1.5, 1.96, 0.03) + a * caja(2.05, ANILLO_OUT, 0.03)
}

/// Matriz vista → cuerpo: Rz(-inclinación) y luego Rx(-cabeceo).
fn matriz_base(incl: f64, cabeceo: f64) -> [V3; 3] {
    let (sz, cz) = incl.sin_cos();
    let (sx, cx) = cabeceo.sin_cos();
    let rz = [[cz, sz, 0.0], [-sz, cz, 0.0], [0.0, 0.0, 1.0]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cx, sx], [0.0, -sx, cx]];
    let mut base = [[0.0; 3]; 3];
    for (i, fila) in base.iter_mut().enumerate() {
        for (j, v) in fila.iter_mut().enumerate() {
            *v = (0..3).map(|k| rx[i][k] * rz[k][j]).sum();
        }
    }
    base
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let radio = num_rango(p, "radio", 0.18, 0.02, 0.45, avisos);
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos);
    let incl = num_rango(p, "inclinacion", 10.0, -60.0, 60.0, avisos) * PI / 180.0;
    let n_lunas = entero_rango(p, "lunas", 3, 0, 4, avisos) as usize;
    let (fx, fy) = centro(p, (0.5, 0.45), avisos);
    let rampa = texto_param(p, "rampa", RAMPA_SATURNO, true, avisos);

    let base = matriz_base(incl, CABECEO);

    // Lunas: órbitas lejanas, algo inclinadas, lentas (más lejos, más lento).
    let lunas = (0..n_lunas)
        .map(|i| {
            let orbita = 2.7 + 0.5 * i as f64;
            let inc = (3.0 + 4.0 * i as f64) * PI / 180.0 * if i % 2 == 0 { 1.0 } else { -1.0 };
            Luna {
                orbita,
                fase: 1.1 + 2.3 * i as f64,
                vel: GIRO_LUNA * (orbita / 2.7).powf(-1.5),
                sinc: inc.sin(),
                cinc: inc.cos(),
            }
        })
        .collect();

    Box::new(Saturno {
        fps: ctx.fps,
        vel,
        rampa,
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        r: radio * ctx.filas as f64,
        base,
        eje: base[1],
        incl,
        luz: norm(LUZ),
        lunas,
    })
}

impl Saturno {
    #[cfg(test)]
    fn nuevo_para_test(ctx: &ComunCtx) -> Saturno {
        let base = matriz_base(10.0f64 * PI / 180.0, CABECEO);
        Saturno {
            fps: ctx.fps,
            vel: 0.0,
            rampa: RAMPA_SATURNO.bytes().collect(),
            cx: ctx.cols as f64 / 2.0,
            cy: ctx.filas as f64 * 0.45,
            r: 0.18 * ctx.filas as f64,
            base,
            eje: base[1],
            incl: 10.0f64 * PI / 180.0,
            luz: norm(LUZ),
            lunas: Vec::new(),
        }
    }

    /// Carácter y nivel para una luminancia 0..1 (None si es demasiado tenue).
    fn pintar(&self, f: f64) -> Option<(u8, u8)> {
        if f < 0.06 {
            return None;
        }
        let n = self.rampa.len();
        let idx = ((f.min(1.0) * n as f64) as usize).min(n - 1);
        let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
        Some((self.rampa[idx], nivel))
    }

    /// Luminancia de una celda de la esfera (punto `p` de la superficie).
    fn esfera(&self, p: V3, giro: f64) -> f64 {
        let d = dot(p, self.luz);
        // Terminador suave; el lado nocturno queda vacío.
        let dia = suave(((d + 0.3) / 0.7).clamp(0.0, 1.0));
        // Bandas suaves en latitud (±15 %) y una ondulación mínima en la
        // longitud que da la sensación de giro.
        let u = [
            dot(self.base[0], p),
            dot(self.base[1], p),
            dot(self.base[2], p),
        ];
        let lat = u[1].clamp(-1.0, 1.0).asin();
        let lon = u[2].atan2(u[0]) - giro;
        // Los bordes de las bandas ondulan con la longitud; dos tormentas
        // ovaladas (una clara y otra oscura) delatan el giro.
        let ond = 0.35 * (lon * 2.0 + 1.0).sin() + 0.2 * (lon * 3.0 - lat * 2.0).sin();
        let ovalo = |lo: f64, la: f64, ax: f64, ay: f64| {
            let dl = (lon - lo + PI).rem_euclid(TAU) - PI;
            let (x, y) = (dl / ax, (lat - la) / ay);
            (-(x * x + y * y)).exp()
        };
        let banda = 0.15 * (lat * 9.0 + ond).sin()
            + 0.04 * (lon * 2.0 + lat * 3.0).sin()
            + 0.3 * ovalo(0.0, 0.35, 0.4, 0.15)
            - 0.22 * ovalo(2.6, -0.3, 0.3, 0.12);
        // Sombra del anillo: se sigue el rayo hacia el sol hasta el ecuador.
        let mut sombra = 1.0;
        let den = dot(self.eje, self.luz);
        if den.abs() > 1e-3 {
            let s = -dot(self.eje, p) / den;
            if s > 0.0 {
                let r = [
                    p[0] + s * self.luz[0],
                    p[1] + s * self.luz[1],
                    p[2] + s * self.luz[2],
                ];
                sombra = 1.0 - 0.5 * densidad(dot(r, r).sqrt());
            }
        }
        dia * (0.3 + 0.7 * d.max(0.0)) * (1.0 + banda) * sombra * (0.35 + 0.65 * p[2])
    }

    /// Lunas de una celda; ocultas si pasan por detrás del planeta.
    fn dibujar_lunas(&self, rej: &mut Rejilla, ts: f64) {
        for lu in &self.lunas {
            let (s, c) = (lu.fase + (ts * lu.vel) % TAU).sin_cos();
            let m = [
                lu.orbita * c,
                lu.orbita * s * lu.sinc,
                lu.orbita * s * lu.cinc,
            ];
            // Cuerpo → vista (transpuesta de la matriz vista → cuerpo).
            let v = [
                self.base[0][0] * m[0] + self.base[1][0] * m[1] + self.base[2][0] * m[2],
                self.base[0][1] * m[0] + self.base[1][1] * m[1] + self.base[2][1] * m[2],
                self.base[0][2] * m[0] + self.base[1][2] * m[1] + self.base[2][2] * m[2],
            ];
            if v[2] < 0.0 && v[0] * v[0] + v[1] * v[1] < 1.0 {
                continue;
            }
            let fx = (self.cx + v[0] * self.r).floor() as i32;
            let fy = (self.cy - v[1] * self.r).floor() as i32;
            // Detrás del anillo (que va por delante de la luna): oculta.
            let a = self.eje;
            if a[2].abs() > 1e-3 {
                let z = -(a[0] * v[0] + a[1] * v[1]) / a[2];
                let rho = (v[0] * v[0] + v[1] * v[1] + z * z).sqrt();
                if (ANILLO_IN..ANILLO_OUT).contains(&rho) && densidad(rho) >= 0.06 && z > v[2] {
                    continue;
                }
            }
            // Mismo carácter; el nivel baja de forma suave al pasar detrás.
            let nivel = (4.0 + (v[2] / 0.6).clamp(-1.0, 1.0)).round() as u8;
            rej.set(fx, fy, b'o', nivel);
        }
    }
}

impl Generador for Saturno {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let ts = t * self.vel;
        let giro = (ts * GIRO) % TAU;
        // Balanceo lento de la vista (nulo con velocidad 0).
        let bal = (TAU * ts / BAL_PERIODO).sin();
        self.base = matriz_base(self.incl + BAL_INCL * bal, CABECEO + BAL_CAB * bal);
        self.eje = self.base[1];
        rej.limpiar();
        let a = self.eje;
        let l = self.luz;
        // Cuadro que cubre el anillo exterior.
        let margen = self.r * ANILLO_OUT * 1.05 + 2.0;
        let x0 = ((self.cx - margen).floor() as i32).max(0);
        let x1 = ((self.cx + margen).ceil() as i32).min(rej.cols - 1);
        let y0 = ((self.cy - margen).floor() as i32).max(0);
        let y1 = ((self.cy + margen).ceil() as i32).min(rej.filas - 1);
        for fy in y0..=y1 {
            for fx in x0..=x1 {
                let dx = (fx as f64 + 0.5 - self.cx) / self.r;
                let dy = (self.cy - fy as f64 - 0.5) / self.r;
                let r2 = dx * dx + dy * dy;
                // Esfera: z de la superficie visible.
                let zs = (r2 < 1.0).then(|| (1.0 - r2).sqrt());
                // Anillo: z donde el rayo corta el plano ecuatorial.
                let mut anillo = None;
                let mut rho_z = 0.0;
                if a[2].abs() > 1e-3 {
                    let z = -(a[0] * dx + a[1] * dy) / a[2];
                    let rho = (r2 + z * z).sqrt();
                    if (ANILLO_IN..ANILLO_OUT).contains(&rho) {
                        let op = densidad(rho);
                        // El anillo cuenta si es denso y va por delante.
                        if op >= 0.06 && zs.is_none_or(|zs| z > zs) {
                            anillo = Some((z, op));
                            rho_z = rho;
                        }
                    }
                }
                let f = if let Some((z, op)) = anillo {
                    // Sombra del planeta sobre el anillo (rayo hacia el sol).
                    let p = [dx, dy, z];
                    let c = dot(p, l);
                    let sombra = if c < 0.0 {
                        let d2 = dot(p, p) - c * c;
                        suave(((d2.sqrt() - 0.97) / 0.08).clamp(0.0, 1.0))
                    } else {
                        1.0
                    };
                    // Textura que gira por zonas (C, B, A), más rápida
                    // dentro; continua en t.
                    let zona: f64 = if rho_z < 1.5 {
                        1.25
                    } else if rho_z < 2.05 {
                        1.75
                    } else {
                        2.15
                    };
                    let u = [dot(self.base[0], p), dot(self.base[2], p)];
                    let ang = u[1].atan2(u[0]) - (ts * GIRO_ANILLO * zona.powf(-1.5)) % TAU;
                    let tex = 1.0
                        + 0.16 * (3.0 * ang + 5.0 * rho_z).sin()
                        + 0.1 * (7.0 * ang - 9.0 * rho_z).sin();
                    0.7 * op * tex * (0.12 + 0.5 * sombra)
                } else if let Some(zs) = zs {
                    self.esfera([dx, dy, zs], giro)
                } else {
                    continue;
                };
                if let Some((ch, nv)) = self.pintar(f) {
                    rej.set(fx, fy, ch, nv);
                }
            }
        }
        self.dibujar_lunas(rej, ts);
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(cols: i32, filas: i32, extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols,
            filas,
            semilla: 7,
            fps: 10,
        };
        let p: toml::Table = extra.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    fn visibles(r: &Rejilla) -> usize {
        r.celdas.iter().filter(|c| c.1 > 0).count()
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen_con(120, 68, ""), gen_con(120, 68, ""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = visibles(&ra);
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        // Las cuatro esquinas quedan vacías.
        for i in [0, 119, 119 * 68, 120 * 68 - 1] {
            assert_eq!(ra.celdas[i].1, 0);
        }
    }

    #[test]
    fn silueta_del_planeta_circular() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 10,
        };
        let mut g = Saturno::nuevo_para_test(&ctx);
        g.luz = [0.0, 0.0, 1.0];
        let (mut min_y, mut max_y, mut ancho) = (i32::MAX, i32::MIN, 0);
        for fy in 0..68 {
            let mut fila = 0;
            for fx in 0..120 {
                let dx = (fx as f64 + 0.5 - g.cx) / g.r;
                let dy = (g.cy - fy as f64 - 0.5) / g.r;
                let r2 = dx * dx + dy * dy;
                if r2 < 1.0
                    && g.pintar(g.esfera([dx, dy, (1.0 - r2).sqrt()], 0.0))
                        .is_some()
                {
                    fila += 1;
                    min_y = min_y.min(fy);
                    max_y = max_y.max(fy);
                }
            }
            ancho = ancho.max(fila);
        }
        let alto = max_y - min_y + 1;
        let razon = ancho as f64 / alto as f64;
        assert!((0.8..=1.25).contains(&razon), "ancho {ancho} alto {alto}");
    }

    #[test]
    fn cambio_entre_ticks_moderado() {
        let mut g = gen_con(120, 68, "");
        let (mut r0, mut r1) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        g.calcular(30, &mut r0);
        g.calcular(31, &mut r1);
        let cambian = r0
            .celdas
            .iter()
            .zip(&r1.celdas)
            .filter(|(a, b)| a != b)
            .count();
        assert!(cambian < visibles(&r0) / 2, "cambian: {cambian}");
    }

    #[test]
    fn sin_panico_en_los_limites() {
        for (c, f) in [(1, 1), (400, 225)] {
            for extra in [
                "",
                "radio = 0.45\ninclinacion = 60.0\nvelocidad = 10.0\nlunas = 4",
                "radio = 0.02\ninclinacion = -60.0\nvelocidad = 0.0\nlunas = 0",
            ] {
                let mut g = gen_con(c, f, extra);
                let mut r = Rejilla::nueva(c, f);
                for j in [0, 1, 1_000_000_000] {
                    g.calcular(j, &mut r);
                }
            }
        }
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con(120, 68, "");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("saturno: {:?} por tick", t0.elapsed() / 300);
    }
}
