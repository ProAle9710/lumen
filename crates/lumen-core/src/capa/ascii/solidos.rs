//! Modo `solidos`: sólidos platónicos (cubo, octaedro, icosaedro, dodecaedro)
//! con caras planas sombreadas, girando despacio en dos ejes. Cada `cambio`
//! segundos el sólido se encoge y el siguiente crece (transición suave).
//! Como el toro: z-buffer por celda, luminancia → rampa, celdas cuadradas y
//! función pura del tiempo (sin estado entre ticks).

use super::{entero_rango, num_rango, suave, texto_param, ComunCtx, Generador, Rejilla, NIVELES};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["radio", "centro", "velocidad", "cambio", "rampa"];

const RAMPA_SOLIDOS: &str = ".,-~:;=!*#$@";
/// Distancia de la cámara al centro (en unidades del radio circunscrito).
const K2: f64 = 6.0;
/// Duración máxima (s) de la transición entre dos sólidos.
const TRANSICION: f64 = 2.5;
/// Marca de luminancia de las celdas de arista (se pintan con `CAR_ARISTA`).
const ARISTA: f64 = 2.0;
const CAR_ARISTA: u8 = b'+';
/// Luz (hacia la fuente, en el espacio de cámara; y hacia arriba), normalizada al usarla.
const LUZ: [f64; 3] = [-0.5, 0.6, -0.65];

type V3 = [f64; 3];

struct Cara {
    verts: Vec<usize>,
    normal: V3,
}

struct Solido {
    v: Vec<V3>,
    caras: Vec<Cara>,
    /// Corrección para que todos se vean de tamaño parecido.
    esc: f64,
}

struct Solidos {
    fps: u32,
    vel: f64,
    cambio: f64,
    rampa: Vec<u8>,
    cx: f64,
    cy: f64,
    k1: f64,
    solidos: Vec<Solido>,
    zbuf: Vec<f64>,
    lum: Vec<f64>,
}

fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cruz(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Construye un sólido convexo a partir de sus vértices y de las normales de
/// sus caras (el dual): cada cara reúne los vértices más alineados con su
/// normal, ordenados por ángulo alrededor de ella.
fn construir(vertices: &[V3], normales: &[V3], esc: f64) -> Solido {
    let v: Vec<V3> = vertices.iter().map(|&p| norm(p)).collect();
    let caras = normales
        .iter()
        .map(|&n| {
            let n = norm(n);
            let max = v.iter().map(|&p| dot(p, n)).fold(f64::MIN, f64::max);
            let mut verts: Vec<usize> = (0..v.len())
                .filter(|&i| dot(v[i], n) > max - 1e-6)
                .collect();
            // Base ortonormal del plano de la cara.
            let aux = if n[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            let u = norm(cruz(n, aux));
            let w = cruz(n, u);
            let ang = |i: usize| dot(v[i], w).atan2(dot(v[i], u));
            verts.sort_by(|&a, &b| ang(a).total_cmp(&ang(b)));
            Cara { verts, normal: n }
        })
        .collect();
    Solido { v, caras, esc }
}

/// Los ocho signos (±1, ±1, ±1).
fn signos() -> Vec<V3> {
    let mut r = Vec::new();
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                r.push([x, y, z]);
            }
        }
    }
    r
}

/// Doce puntos (0, ±a, ±b) y sus permutaciones cíclicas.
fn ciclicos(a: f64, b: f64) -> Vec<V3> {
    let mut r = Vec::new();
    for sa in [-a, a] {
        for sb in [-b, b] {
            r.push([0.0, sa, sb]);
            r.push([sa, sb, 0.0]);
            r.push([sb, 0.0, sa]);
        }
    }
    r
}

fn crear_solidos() -> Vec<Solido> {
    let phi = (1.0 + 5f64.sqrt()) / 2.0;
    let ejes: Vec<V3> = vec![
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let cubo = signos();
    let ico = ciclicos(1.0, phi);
    let mut dodeca = signos();
    dodeca.extend(ciclicos(phi, 1.0 / phi));
    vec![
        construir(&cubo, &ejes, 0.85),
        construir(&ejes, &cubo, 1.0),
        construir(&ico, &dodeca, 0.95),
        construir(&dodeca, &ico, 0.92),
    ]
}

/// Lee `centro` = [x, y] en 0..1 (por defecto [0.5, 0.5]) con aviso.
fn centro(p: &toml::Table, avisos: &mut Vec<String>) -> (f64, f64) {
    let aviso = "centro: se esperaba [x, y] en 0..1, se usa [0.5, 0.5]";
    let Some(v) = p.get("centro") else {
        return (0.5, 0.5);
    };
    let n = |v: &toml::Value| v.as_float().or(v.as_integer().map(|i| i as f64));
    match v.as_array() {
        Some(a) if a.len() == 2 => match (n(&a[0]), n(&a[1])) {
            (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => (x, y),
            _ => {
                avisos.push(aviso.into());
                (0.5, 0.5)
            }
        },
        _ => {
            avisos.push(aviso.into());
            (0.5, 0.5)
        }
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let radio = num_rango(p, "radio", 0.33, 0.02, 1.0, avisos);
    let (fx, fy) = centro(p, avisos);
    let n = (ctx.cols * ctx.filas) as usize;
    Box::new(Solidos {
        fps: ctx.fps,
        vel: num_rango(p, "velocidad", 0.35, 0.0, 10.0, avisos),
        cambio: entero_rango(p, "cambio", 25, 5, 3600, avisos) as f64,
        rampa: texto_param(p, "rampa", RAMPA_SOLIDOS, true, avisos),
        cx: fx * ctx.cols as f64,
        cy: fy * ctx.filas as f64,
        // El radio circunscrito (1) mide `radio` × alto en el plano del centro.
        k1: radio * ctx.filas as f64 * K2,
        solidos: crear_solidos(),
        zbuf: vec![0.0; n],
        lum: vec![0.0; n],
    })
}

/// Dibuja un sólido con la rotación (sa, ca, sb, cb) y la escala dadas.
#[allow(clippy::too_many_arguments)]
fn dibujar(
    s: &Solido,
    escala: f64,
    giro: [f64; 4],
    g: &Solidos,
    cols: i32,
    filas: i32,
    zbuf: &mut [f64],
    lum: &mut [f64],
) {
    if escala <= 1e-3 {
        return;
    }
    let [sa, ca, sb, cb] = giro;
    let rot = |v: V3| -> V3 {
        let x1 = v[0] * ca + v[2] * sa;
        let z1 = -v[0] * sa + v[2] * ca;
        [x1, v[1] * cb - z1 * sb, v[1] * sb + z1 * cb]
    };
    let e = escala * s.esc;
    let luz = norm(LUZ);
    // Vértices en el espacio de cámara y su proyección (x, y, 1/z).
    let cam: Vec<V3> =
        s.v.iter()
            .map(|&v| {
                let r = rot(v);
                [r[0] * e, r[1] * e, r[2] * e + K2]
            })
            .collect();
    let pry: Vec<[f64; 3]> = cam
        .iter()
        .map(|c| {
            let ooz = 1.0 / c[2];
            [g.cx + g.k1 * ooz * c[0], g.cy - g.k1 * ooz * c[1], ooz]
        })
        .collect();
    let mut aristas: Vec<(usize, usize)> = Vec::new();
    for cara in &s.caras {
        let n = rot(cara.normal);
        if dot(n, cam[cara.verts[0]]) >= 0.0 {
            continue; // mira hacia atrás
        }
        let nv = cara.verts.len();
        for k in 0..nv {
            aristas.push((cara.verts[k], cara.verts[(k + 1) % nv]));
        }
        let pts: Vec<[f64; 3]> = cara.verts.iter().map(|&i| pry[i]).collect();
        let (p0, p1, p2) = (pts[0], pts[1], pts[2]);
        let (dx1, dy1, dz1) = (p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]);
        let (dx2, dy2, dz2) = (p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]);
        let det = dx1 * dy2 - dx2 * dy1;
        if det.abs() < 1e-9 {
            continue;
        }
        let (a, b) = ((dz1 * dy2 - dz2 * dy1) / det, (dx1 * dz2 - dx2 * dz1) / det);
        let signo = det.signum();
        let base = 0.15 + 0.85 * dot(n, luz).max(0.0);
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for q in &pts {
            x0 = x0.min(q[0]);
            x1 = x1.max(q[0]);
            y0 = y0.min(q[1]);
            y1 = y1.max(q[1]);
        }
        let (ix0, ix1) = ((x0.floor() as i32).max(0), (x1.ceil() as i32).min(cols - 1));
        let (iy0, iy1) = (
            (y0.floor() as i32).max(0),
            (y1.ceil() as i32).min(filas - 1),
        );
        for fy in iy0..=iy1 {
            for fx in ix0..=ix1 {
                let (px, py) = (fx as f64 + 0.5, fy as f64 + 0.5);
                // Distancia (en celdas) al borde más cercano; < 0 = fuera.
                let mut dist = f64::MAX;
                for k in 0..pts.len() {
                    let (u, w) = (pts[k], pts[(k + 1) % pts.len()]);
                    let (ex, ey) = (w[0] - u[0], w[1] - u[1]);
                    let len = (ex * ex + ey * ey).sqrt();
                    if len < 1e-9 {
                        continue;
                    }
                    let d = signo * (ex * (py - u[1]) - ey * (px - u[0])) / len;
                    dist = dist.min(d);
                    if dist < 0.0 {
                        break;
                    }
                }
                if dist < 0.0 || dist == f64::MAX {
                    continue;
                }
                let ooz = a * (px - p0[0]) + b * (py - p0[1]) + p0[2];
                let i = (fy * cols + fx) as usize;
                if ooz > zbuf[i] {
                    zbuf[i] = ooz;
                    // Gradiente suave por profundidad: reparte en el tiempo los cambios de carácter.
                    lum[i] = (base + 0.35 * (ooz * K2 - 1.0)).clamp(0.05, 0.98);
                }
            }
        }
    }

    // Aristas como líneas continuas celda a celda (con prueba de z; un pequeño
    // sesgo les deja ganar a las caras que tocan).
    for (a, b) in aristas {
        let (pa, pb) = (pry[a], pry[b]);
        let pasos = (pb[0] - pa[0])
            .abs()
            .max((pb[1] - pa[1]).abs())
            .ceil()
            .max(1.0) as i32;
        for k in 0..=pasos {
            let f = k as f64 / pasos as f64;
            let x = (pa[0] + (pb[0] - pa[0]) * f).floor() as i32;
            let y = (pa[1] + (pb[1] - pa[1]) * f).floor() as i32;
            if x < 0 || y < 0 || x >= cols || y >= filas {
                continue;
            }
            let ooz = (pa[2] + (pb[2] - pa[2]) * f) * 1.01;
            let i = (y * cols + x) as usize;
            if ooz >= zbuf[i] {
                zbuf[i] = ooz;
                lum[i] = ARISTA;
            }
        }
    }
}

impl Generador for Solidos {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64;
        let (sa, ca) = (t * self.vel + 0.6).sin_cos();
        let (sb, cb) = (t * self.vel * 0.55 + 0.7).sin_cos();
        let (cols, filas) = (rej.cols, rej.filas);
        let mut zbuf = std::mem::take(&mut self.zbuf);
        let mut lum = std::mem::take(&mut self.lum);
        zbuf.fill(0.0);
        lum.fill(0.0);

        // Qué sólido toca y en qué punto de la transición estamos.
        let ciclo = (t / self.cambio).floor();
        let local = t - ciclo * self.cambio;
        let tr = TRANSICION.min(self.cambio / 3.0);
        let n = self.solidos.len();
        let actual = (ciclo as i64).rem_euclid(n as i64) as usize;
        let siguiente = (actual + 1) % n;
        let giro = [sa, ca, sb, cb];
        let w = ((local - (self.cambio - tr)) / tr).clamp(0.0, 1.0);
        let (sale, entra) = if w <= 0.0 {
            (1.0, 0.0)
        } else {
            // Se solapan un poco: el primero casi se ha ido cuando asoma el otro.
            (
                1.0 - suave((w * 1.4).clamp(0.0, 1.0)),
                suave((w * 1.4 - 0.4).clamp(0.0, 1.0)),
            )
        };
        dibujar(
            &self.solidos[actual],
            sale,
            giro,
            self,
            cols,
            filas,
            &mut zbuf,
            &mut lum,
        );
        dibujar(
            &self.solidos[siguiente],
            entra,
            giro,
            self,
            cols,
            filas,
            &mut zbuf,
            &mut lum,
        );

        let n = self.rampa.len();
        for fy in 0..filas {
            for fx in 0..cols {
                let i = (fy * cols + fx) as usize;
                let l = lum[i];
                if zbuf[i] == 0.0 || l <= 0.0 {
                    rej.set(fx, fy, b' ', 0);
                } else if l >= ARISTA {
                    rej.set(fx, fy, CAR_ARISTA, NIVELES);
                } else {
                    let f = l.clamp(0.0, 1.0);
                    let idx = ((f * n as f64) as usize).min(n - 1);
                    let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
                    rej.set(fx, fy, self.rampa[idx], nivel);
                }
            }
        }
        self.zbuf = zbuf;
        self.lum = lum;
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 10,
        };
        let p: toml::Table = extra.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_visible_y_parcial() {
        let (mut a, mut b) = (gen_con(""), gen_con(""));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        // Las esquinas quedan vacías.
        assert_eq!(ra.celdas[0].1, 0);
    }

    #[test]
    fn caras_de_los_solidos() {
        let s = crear_solidos();
        let esperado = [(6, 4), (8, 3), (20, 3), (12, 5)];
        for (sol, (caras, lados)) in s.iter().zip(esperado) {
            assert_eq!(sol.caras.len(), caras);
            assert!(sol.caras.iter().all(|c| c.verts.len() == lados));
        }
    }

    #[test]
    fn transicion_sin_saltos_grandes() {
        let mut g = gen_con("cambio = 6");
        let mut ant = Rejilla::nueva(120, 68);
        let mut act = Rejilla::nueva(120, 68);
        g.calcular(0, &mut ant);
        let mut peor = 0.0f64;
        // Dos cambios completos (12 s a 10 fps).
        for j in 1..=130 {
            g.calcular(j, &mut act);
            // Un cambio de carácter de una cara entera es normal; un salto real sería
            // que aparezcan o desaparezcan muchas celdas de golpe.
            let cambian = ant
                .celdas
                .iter()
                .zip(&act.celdas)
                .filter(|(a, b)| (a.1 > 0) != (b.1 > 0))
                .count();
            let vis = act.celdas.iter().filter(|c| c.1 > 0).count().max(600);
            peor = peor.max(cambian as f64 / vis as f64);
            std::mem::swap(&mut ant, &mut act);
        }
        assert!(
            peor < 0.25,
            "fracción máxima de celdas que aparecen o desaparecen: {peor}"
        );
    }

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con("cambio = 6");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("solidos: {:?} por tick", t0.elapsed() / 300);
    }
}
