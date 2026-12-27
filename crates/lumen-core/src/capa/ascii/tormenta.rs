//! Modo `tormenta`: tormenta lejana en el mar. Nubes de tormenta como
//! volúmenes sombreados (ruido suave que se desplaza lento), lluvia fina en
//! diagonal y un mar en líneas ocultas algo más agitado que el del `faro`.
//! Los relámpagos iluminan las nubes desde dentro con fundidos (ataque ~0,35 s,
//! decaimiento ~1,7 s) y se reflejan tenues en el agua; el rayo, si lo hay, es
//! fino, nace en las nubes, no pasa del horizonte y también aparece y se
//! desvanece. Función pura del tick, sin estado.

use super::{
    curvas_mar, esc_diseno, hash, num_rango, suave, sumar_onda, unitario, ComunCtx, Generador,
    Rejilla, NIVELES,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["horizonte", "lluvia", "relampagos", "viento", "velocidad"];

/// Altura de la cámara sobre el agua y curvas de profundidad (con 68 filas).
const CAMARA: f64 = 3.0;
const CURVAS: usize = 32;
const Z_LEJOS: f64 = 70.0;
/// Retícula de ruido (potencias de 2: envuelve sin costuras).
const RW: usize = 128;
const RH: usize = 64;
/// Ataque y decaimiento de un relámpago (s).
const ATAQUE: f64 = 0.4;
const DECAE: f64 = 1.7;
/// Ramas de caracteres de las nubes (de tenue a denso).
const NUBE: &[u8] = b".:+*#";

struct Onda {
    kx: f64,
    kz: f64,
    amp: f64,
    w: f64,
    fase: f64,
}

/// Relámpago activo en un tick: centro del resplandor y su intensidad.
struct Luz {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    /// Iluminación de las nubes (0..1) y opacidad del rayo (0..1).
    amp: f64,
    rayo: f64,
    semilla: u64,
}

struct Tormenta {
    fps: u32,
    /// Celdas por unidad de diseño (`esc_diseno`).
    esc: f64,
    vel: f64,
    lluvia: f64,
    viento: f64,
    periodo: f64,
    semilla: u64,
    olas: Vec<Onda>,
    hy: f64,
    base: f64,
    cx: f64,
    foco: f64,
    zs: Vec<f64>,
    tabla: Vec<f64>,
    tope: Vec<f64>,
    ys: Vec<f64>,
    luces: Vec<Luz>,
}

/// Sube una celda solo si el nivel nuevo supera al actual.
fn subir(rej: &mut Rejilla, x: i32, y: i32, ch: u8, nivel: u8) {
    if x < 0 || y < 0 || x >= rej.cols || y >= rej.filas {
        return;
    }
    if rej.celdas[(y * rej.cols + x) as usize].1 < nivel {
        rej.set(x, y, ch, nivel);
    }
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let hor = num_rango(p, "horizonte", 0.6, 0.35, 0.75, avisos);
    let lluvia = num_rango(p, "lluvia", 0.6, 0.0, 1.0, avisos);
    let rel = num_rango(p, "relampagos", 6.0, 0.0, 20.0, avisos);
    let viento = num_rango(p, "viento", -0.3, -1.0, 1.0, avisos);
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 3.0, avisos);
    let (cols, filas) = (ctx.cols as f64, ctx.filas as f64);
    // Mar más picado que el del faro: más amplitud y más ondas cruzadas.
    let defs = [
        (0.0, 7.0, 1.0),
        (24.0, 4.6, 0.8),
        (-28.0, 3.2, 0.6),
        (8.0, 10.0, 0.9),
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
                amp: 0.1 * 4.6 * a,
                w: 0.7 * k.sqrt(),
                fase: i as f64 * 1.7,
            }
        })
        .collect();
    let hy = hor * filas;
    let foco = 0.6 * filas;
    let z_cerca = (CAMARA * foco / (filas - hy - 1.0).max(1.0)).max(1.0);
    let curvas = curvas_mar(CURVAS, ctx.filas);
    let r = (Z_LEJOS / z_cerca).powf(1.0 / (curvas - 1) as f64);
    let zs = (0..curvas).map(|i| z_cerca * r.powi(i as i32)).collect();
    let tabla = (0..RW * RH)
        .map(|i| {
            unitario(hash(
                ctx.semilla ^ 0x7031,
                (i % RW) as i64,
                (i / RW) as i64,
                0,
            ))
        })
        .collect();
    Box::new(Tormenta {
        fps: ctx.fps,
        esc: esc_diseno(ctx.filas),
        vel,
        lluvia,
        viento,
        periodo: if rel > 0.0 { 60.0 / rel } else { 0.0 },
        semilla: ctx.semilla,
        olas,
        hy,
        base: 0.72 * hy,
        cx: cols / 2.0,
        foco,
        zs,
        tabla,
        tope: vec![0.0; ctx.cols as usize],
        ys: vec![0.0; ctx.cols as usize],
        luces: Vec::new(),
    })
}

/// Pulso con fundidos: sube con smoothstep y baja con una cola suave.
fn pulso(tau: f64) -> f64 {
    if tau <= 0.0 {
        0.0
    } else if tau < ATAQUE {
        suave(tau / ATAQUE)
    } else {
        (1.0 - suave(((tau - ATAQUE) / DECAE).min(1.0))).powf(1.5)
    }
}

impl Tormenta {
    /// Ruido de valor sobre la retícula (envuelve en ambos ejes).
    fn ruido(&self, x: f64, y: f64) -> f64 {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (suave(x - ix), suave(y - iy));
        let (ix, iy) = (ix as i64 as usize, iy as i64 as usize);
        let v = |dx: usize, dy: usize| {
            self.tabla[((iy.wrapping_add(dy)) & (RH - 1)) * RW + ((ix.wrapping_add(dx)) & (RW - 1))]
        };
        let a = v(0, 0) + (v(1, 0) - v(0, 0)) * fx;
        let b = v(0, 1) + (v(1, 1) - v(0, 1)) * fx;
        a + (b - a) * fy
    }

    /// Octavas 1 y 2 (masas grandes y medianas), cada una con su giro de
    /// retícula para que ningún borde siga los ejes.
    fn masas(&self, x: f64, y: f64, t: f64) -> f64 {
        let o1 = self.ruido(
            (x * 0.92 + y * 0.39) * 0.038 + 40.0 - t * 0.010,
            (y * 0.92 - x * 0.39) * 0.058 + t * 0.002,
        );
        let o2 = self.ruido(
            (x * 0.64 - y * 0.77) * 0.085 + 9.1 - t * 0.022,
            (y * 0.64 + x * 0.77) * 0.110 + 3.3 + t * 0.004,
        );
        0.6 * o1 + 0.3 * o2
    }

    /// Octava fina (deshilacha los bordes).
    fn fino(&self, x: f64, y: f64, t: f64) -> f64 {
        0.1 * self.ruido(
            (x * 0.98 - y * 0.17) * 0.21 + 70.0 - t * 0.040,
            (y * 0.98 + x * 0.17) * 0.26 + 11.0,
        )
    }

    /// Relámpagos activos en el instante `t` (s).
    fn calcular_luces(&mut self, t: f64) {
        self.luces.clear();
        if self.periodo <= 0.0 {
            return;
        }
        let k1 = (t / self.periodo).floor() as i64;
        for k in (k1 - 2)..=k1 {
            let h = |i: i64| unitario(hash(self.semilla ^ 0x71, k, i, 0));
            let t0 = (k as f64 + 0.15 + 0.7 * h(0)) * self.periodo;
            let tau = t - t0;
            if !(0.0..4.0).contains(&tau) {
                continue;
            }
            let doble = h(1) > 0.5;
            let mut e = pulso(tau);
            if doble {
                e += 0.6 * pulso(tau - 0.7);
            }
            let amp = (0.7 + 0.3 * h(2)) * e.min(1.0);
            let rayo = if h(3) < 0.65 {
                let b = tau - 0.1;
                if b > 0.0 {
                    suave((b / 0.25).min(1.0)) * (1.0 - suave(((b - 0.25) / 0.7).clamp(0.0, 1.0)))
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if amp <= 0.003 && rayo <= 0.0 {
                continue;
            }
            self.luces.push(Luz {
                cx: (0.15 + 0.7 * h(4)) * self.cx * 2.0,
                cy: (0.25 + 0.3 * h(5)) * self.base,
                rx: (0.10 + 0.06 * h(6)) * self.cx * 2.0,
                ry: 0.38 * self.base,
                amp,
                rayo,
                semilla: self.semilla ^ (k as u64).wrapping_mul(0x9E37_79B9),
            });
        }
    }

    /// Nubes de tormenta con volumen y resplandor de los relámpagos.
    fn nubes(&self, rej: &mut Rejilla, t: f64) {
        let (cols, filas) = (rej.cols, rej.filas);
        let alto = ((self.base * 1.1).ceil() as i32).min(filas);
        let amb = 0.10 * self.luces.iter().map(|l| l.amp).fold(0.0, f64::max);
        for fy in 0..alto {
            let y = fy as f64 + 0.5;
            // Más densas abajo (vientre de la nube); la base se deshilacha.
            let bajo = (y / self.base).min(1.2);
            for fx in 0..cols {
                let x = fx as f64 + 0.5;
                let (xu, yu) = (x / self.esc, y / self.esc);
                let m = self.masas(xu, yu, t);
                // Descarte barato: ni con la octava fina llegaría a haber nube.
                if self.luces.is_empty() && ((m + 0.1 - 0.45) * 3.4 + 0.4 * bajo) <= 0.0 {
                    continue;
                }
                let fi = self.fino(xu, yu, t);
                let ml = self.masas(xu - 1.6, yu - 1.3, t);
                let d = m + fi;
                // Borde inferior irregular: el ruido desplaza el corte.
                let borde = suave(
                    ((self.base - y) / (0.25 * self.base).max(1.0) + (d - 0.45) * 2.2)
                        .clamp(0.0, 1.0),
                );
                let v = (((d - 0.45) * 3.4) + 0.4 * bajo).clamp(0.0, 1.0) * borde;
                if v <= 0.0 && self.luces.is_empty() {
                    continue;
                }
                let relieve = ((m - ml) * 7.0).clamp(-1.0, 1.0);
                // Resplandor desde dentro: más fuerte donde la nube es espesa.
                let mut glow = 0.0;
                for l in &self.luces {
                    let (dx, dy) = ((x - l.cx) / l.rx, (y - l.cy) / l.ry);
                    glow += l.amp * (-(dx * dx + dy * dy)).exp();
                }
                let glow = glow.min(1.0);
                let ve = (v + 0.5 * glow * v.sqrt() + 0.1 * amb).clamp(0.0, 1.0);
                if ve < 0.08 {
                    continue;
                }
                let f = 0.07 + 0.26 * v + 0.12 * relieve * v + glow * (0.15 + 0.85 * v) + amb * v;
                let idx = ((ve * NUBE.len() as f64) as usize).min(NUBE.len() - 1);
                let nivel = 1 + (f.clamp(0.0, 1.0) * (NIVELES - 1) as f64).round() as u8;
                rej.set(fx, fy, NUBE[idx], nivel.min(NIVELES));
            }
        }
    }

    /// Rayo fino: del interior de las nubes hacia el horizonte.
    fn rayo(&self, rej: &mut Rejilla) {
        for l in &self.luces {
            if l.rayo < 0.01 {
                continue;
            }
            let y0 = (l.cy - 0.25 * l.ry).max(1.0) as i32;
            let y1 = (self.hy - 1.0) as i32;
            let xb = |y: i32| {
                let u = (y - y0) as f64 / (y1 - y0).max(1) as f64;
                let r = self.ruido_hash(l.semilla, y as f64 / self.esc * 0.3);
                let giro = (self.ruido_hash(l.semilla ^ 5, 0.0) - 0.5) * 14.0 * u;
                l.cx + ((r - 0.5) * 7.0 + giro) * self.esc
            };
            let nivel = 1 + (l.rayo * 6.5).round() as u8;
            for y in y0..=y1 {
                // Entrada tramada: con poca opacidad solo parte de las filas
                // se dibuja, así el rayo se funde en vez de aparecer de golpe.
                let u = unitario(hash(l.semilla, y as i64, 0, 0x3B));
                if u >= l.rayo * 8.0 {
                    continue;
                }
                let (a, b) = (xb(y), xb(y + 1));
                let ch = if b - a > 0.6 {
                    b'\\'
                } else if a - b > 0.6 {
                    b'/'
                } else {
                    b'|'
                };
                // Más tenue al acercarse al horizonte.
                let n = nivel.saturating_sub(((y - y0) * 2 / (y1 - y0).max(1)) as u8);
                for dx in 0..(self.esc.round() as i32).max(1) {
                    subir(rej, a.floor() as i32 + dx, y, ch, n.max(1));
                }
            }
        }
    }

    /// Ruido 1D suave y determinista para el trazo del rayo.
    fn ruido_hash(&self, sem: u64, x: f64) -> f64 {
        let (ix, fr) = (x.floor(), suave(x - x.floor()));
        let h = |d: i64| unitario(hash(sem, ix as i64 + d, 0, 7));
        h(0) + (h(1) - h(0)) * fr
    }

    /// Lluvia fina en diagonal: dos capas de gotas que caen a distinta velocidad.
    fn lluvia(&self, rej: &mut Rejilla, t: f64) {
        if self.lluvia <= 0.0 {
            return;
        }
        let (cols, filas) = (rej.cols, rej.filas);
        let w = self.viento * 0.5;
        let y_ini = 0;
        let capas = [
            (18.0, 8.0, 2.2, 0.3, 0x11_i64),
            (12.0, 11.0, 1.8, 0.2, 0x22),
        ];
        let luz: f64 = self.luces.iter().map(|l| l.amp).fold(0.0, f64::max);
        for fy in y_ini.max(0)..filas {
            let y = fy as f64 + 0.5;
            let cerca = if y > self.hy { 1 } else { 0 };
            for &(v, largo, ancho, dens, sal) in &capas {
                let (v, largo, ancho) = (v * self.esc, largo * self.esc, ancho * self.esc);
                let dens = dens * self.lluvia;
                // Columna de la gota: constante a lo largo de su trayectoria.
                let k = (0.5 - w * (y - v * t)).floor() as i64;
                let q0 = (y - v * t) / largo;
                let corte = ancho / largo;
                for fx in 0..cols {
                    let c = fx as i64 + k;
                    // Fase propia por columna: sin bandas horizontales.
                    let q = q0 + self.tabla[((c + sal) & (RW as i64 - 1)) as usize];
                    let slot = q.floor();
                    if q - slot >= corte {
                        continue;
                    }
                    let h = unitario(hash(self.semilla ^ 0x5A, c, slot as i64, sal));
                    if h >= dens {
                        continue;
                    }
                    let ch = if h < dens * 0.12 {
                        b','
                    } else if h < dens * 0.22 {
                        b'\''
                    } else if w.abs() < 0.08 {
                        b'|'
                    } else if w < 0.0 {
                        b'/'
                    } else {
                        b'\\'
                    };
                    let nivel = 3 + cerca + (luz * 2.0).round() as u8;
                    subir(rej, fx, fy, ch, nivel.min(NIVELES));
                }
            }
        }
    }
}

impl Generador for Tormenta {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let t = j as f64 / self.fps as f64 * self.vel;
        let (cols, filas) = (rej.cols, rej.filas);
        rej.limpiar();
        let nc = cols as usize;
        self.calcular_luces(t);
        self.nubes(rej, t);

        // Mar: curvas de profundidad con horizonte flotante.
        let tm = t * 1.25;
        self.tope.fill(filas as f64);
        for (iz, &z) in self.zs.iter().enumerate() {
            let y0 = self.hy + CAMARA * self.foco / z;
            let por_celda = z / self.foco;
            let x = (0.5 - self.cx) * por_celda;
            self.ys.fill(y0);
            for o in &self.olas {
                let fase = o.kx * x + o.kz * z + o.w * tm + o.fase;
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
                let cresta = curv > 0.4;
                // Solo líneas horizontales, como el faro; algo más de crestas.
                let ch = if curv > 0.9 {
                    b'^'
                } else if cresta || pend.abs() > 0.3 {
                    b'~'
                } else if pend.abs() < 0.1 {
                    b'_'
                } else if pend < 0.0 {
                    b'~'
                } else {
                    b'-'
                };
                let mut f = 0.07 + 0.16 * cerca * cerca + if cresta { 0.1 } else { 0.0 };
                // Reflejo tenue del relámpago: más visible en las crestas.
                let brillo = if cresta || pend.abs() > 0.3 {
                    1.0
                } else {
                    0.35
                };
                for l in &self.luces {
                    if l.amp <= 0.003 {
                        continue;
                    }
                    let sx = l.rx * (0.7 + 0.8 * cerca);
                    let dx = (fx as f64 + 0.5 - l.cx) / sx;
                    f += 0.6 * l.amp * (-dx * dx).exp() * brillo * (0.45 + 0.55 * cerca);
                }
                let nivel = 1 + (f.clamp(0.0, 1.0) * (NIVELES - 1) as f64).round() as u8;
                rej.set(fx as i32, fila as i32, ch, nivel.min(NIVELES));
            }
        }

        self.rayo(rej);
        // La lluvia acota su velocidad efectiva (1,5x): más rápido, las gotas
        // avanzarían más que su longitud por tick y se verían saltar.
        let t_ll = j as f64 / self.fps as f64 * self.vel.min(1.5);
        self.lluvia(rej, t_ll);
    }

    fn anima(&self) -> bool {
        self.vel != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen_con(src: &str) -> Box<dyn Generador> {
        gen_en(src, 120, 68)
    }

    fn gen_en(src: &str, cols: i32, filas: i32) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols,
            filas,
            semilla: 7,
            fps: 15,
        };
        let p: toml::Table = src.parse().unwrap();
        nuevo(&p, &ctx, &mut Vec::new())
    }

    fn gen() -> Box<dyn Generador> {
        gen_con("")
    }

    fn cambian(a: &Rejilla, b: &Rejilla) -> usize {
        a.celdas
            .iter()
            .zip(&b.celdas)
            .filter(|(x, y)| x != y)
            .count()
    }

    /// Con celdas la mitad de grandes la imagen es la misma, con más detalle.
    #[test]
    fn misma_composicion_al_doble_de_resolucion() {
        let (mut a, mut b) = (
            gen_en("lluvia = 0.0", 120, 68),
            gen_en("lluvia = 0.0", 240, 136),
        );
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(240, 136));
        a.calcular(30, &mut ra);
        b.calcular(30, &mut rb);
        let (mut distintas, mut visibles) = (0, 0);
        for y in 0..36 {
            for x in 0..120 {
                let va = i32::from(ra.celdas[(y * 120 + x) as usize].1);
                let vb = i32::from(rb.celdas[(y * 2 * 240 + x * 2) as usize].1);
                visibles += i32::from(va > 0);
                distintas += i32::from((va - vb).abs() > 1);
            }
        }
        assert!(visibles > 200, "visibles: {visibles}");
        assert!(
            distintas * 10 < visibles,
            "distintas: {distintas} de {visibles}"
        );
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
        assert!(
            vis > 500 && vis < ra.celdas.len() * 9 / 10,
            "visibles: {vis}"
        );
    }

    /// Máximo de celdas cambiadas entre ticks consecutivos a `fps`, en `segs`
    /// segundos con muchos relámpagos.
    fn peor_cambio(fps: u32, segs: u32, src: &str) -> f64 {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps,
        };
        let p: toml::Table = src.parse().unwrap();
        let mut g = nuevo(&p, &ctx, &mut Vec::new());
        let (mut a, mut b) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        let total = a.celdas.len();
        let mut peor = 0;
        g.calcular(0, &mut a);
        for j in 1..=(segs * fps) as i64 {
            g.calcular(j, &mut b);
            peor = peor.max(cambian(&a, &b));
            std::mem::swap(&mut a, &mut b);
        }
        peor as f64 / total as f64
    }

    #[test]
    fn sin_saltos_con_relampagos() {
        // Prueba de escala: el mismo intervalo a 15 y a 60 fps. Un cambio
        // gradual reparte su variación en 4x más ticks; un salto real no baja.
        // Se separa en relámpagos/nubes y lluvia: sumados, a 15 fps los
        // cambios se solapan y comprimen la razón.
        for (src, tope) in [
            ("relampagos = 20.0\nlluvia = 0.0", 0.25),
            ("relampagos = 0.0", 0.20),
        ] {
            let m1 = peor_cambio(15, 130, src);
            let m4 = peor_cambio(60, 130, src);
            eprintln!("tormenta ({src:?}): {m1:.4} a 15 fps, {m4:.4} a 60 fps");
            assert!(m1 < tope, "{src:?}: máximo a 15 fps: {m1}");
            assert!(
                m1 > 2.5 * m4,
                "{src:?}: salto: {m1} a 15 fps vs {m4} a 60 fps"
            );
        }
        // Escena completa: solo tope absoluto (medido ~26 %).
        let m = peor_cambio(15, 130, "relampagos = 20.0");
        eprintln!("tormenta (completa): peor cambio por tick {m:.4} a 15 fps");
        assert!(m < 0.32, "escena completa: {m}");
    }

    #[test]
    fn relampago_ilumina_con_fundido() {
        let mut g = gen_con("relampagos = 4.0\nlluvia = 0.0");
        let mut r = Rejilla::nueva(120, 68);
        let mut sumas = Vec::new();
        for j in 0..1800 {
            g.calcular(j, &mut r);
            let s: u32 = r.celdas[..120 * 40].iter().map(|c| c.1 as u32).sum();
            sumas.push(s);
        }
        let (mn, mx) = (
            *sumas.iter().min().unwrap() as f64,
            *sumas.iter().max().unwrap() as f64,
        );
        assert!(mx > mn * 1.2, "sin relámpagos visibles: {mn}..{mx}");
        // Sin saltos de luz bruscos entre ticks consecutivos.
        for w in sumas.windows(2) {
            let d = (w[1] as f64 - w[0] as f64).abs();
            assert!(d < 0.3 * (mx - mn), "salto de luz {d} (rango {mn}..{mx})");
        }
    }

    #[test]
    fn parametros_invalidos_avisan() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 1,
            fps: 15,
        };
        let p: toml::Table = "lluvia = 5.0\nrelampagos = -1.0\nviento = \"x\"\nhorizonte = 0.0"
            .parse()
            .unwrap();
        let mut avisos = Vec::new();
        nuevo(&p, &ctx, &mut avisos);
        assert!(avisos.len() >= 4, "avisos: {avisos:?}");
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
                "lluvia = 1.0\nrelampagos = 20.0\nviento = 1.0\nhorizonte = 0.75\nvelocidad = 3.0",
                "lluvia = 0.0\nrelampagos = 0.0\nviento = -1.0\nhorizonte = 0.35\nvelocidad = 0.0",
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

    #[test]
    #[ignore]
    fn tiempo_por_tick() {
        let mut g = gen_con("relampagos = 20.0");
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..600 {
            g.calcular(j, &mut r);
        }
        eprintln!("tormenta: {:?} por tick", t0.elapsed() / 600);
        // Peor caso: solo ticks con relámpago activo (nubes iluminadas).
        // Preciso: se mide el brillo de las nubes y se toma la mitad superior.
        let suma = |r: &Rejilla| r.celdas[..120 * 30].iter().map(|c| c.1 as u32).sum::<u32>();
        let sumas: Vec<u32> = (0..3000)
            .map(|j| {
                g.calcular(j, &mut r);
                suma(&r)
            })
            .collect();
        let (mn, mx) = (*sumas.iter().min().unwrap(), *sumas.iter().max().unwrap());
        let umbral = mn + (mx - mn) / 2;
        let mut n = 0;
        let mut tot = std::time::Duration::ZERO;
        for j in 0..3000 {
            let t = std::time::Instant::now();
            g.calcular(j, &mut r);
            let d = t.elapsed();
            if sumas[j as usize] > umbral {
                tot += d;
                n += 1;
            }
        }
        eprintln!(
            "tormenta (rel. 20/min, {n} ticks): {:?} por tick",
            tot / n.max(1)
        );
    }
}
