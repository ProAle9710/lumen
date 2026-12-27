//! Modo `faro`: costa de noche con un faro sobre un promontorio rocoso. El mar
//! usa el estilo de líneas ocultas de `oceano` (versión más simple) y el haz
//! del faro gira despacio: dos haces opuestos cuya proyección se acorta y se
//! hace brillante al apuntar al espectador, y que iluminan las crestas de las
//! olas por donde pasan. Función pura del tick, sin estado.

use super::{
    bool_param, curvas_mar, esc_diseno, hash, num_rango, ruido, suave, texto_param, unitario,
    ComunCtx, Generador, Rejilla, NIVELES, VACIA,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "horizonte", "lado", "estrellas", "deslumbrar"];

/// Altura de la cámara sobre el agua y curvas de profundidad (con 68 filas).
const CAMARA: f64 = 3.0;
const CURVAS: usize = 34;
const Z_LEJOS: f64 = 70.0;
/// Alcance del haz sobre el agua (fracción del ancho).
const ALCANCE: f64 = 0.42;
const MAR: &[u8] = b".:-=+*#@";
/// Exponente del lóbulo del deslumbramiento: cos^6 del ángulo entre el haz y
/// la dirección al espectador (anchura a media altura ~0,94 rad, ~2,2 s a 4 vueltas/min).
/// Un lóbulo ancho mantiene bajo el cambio por tick de la subida del halo.
const LOBULO: i32 = 6;

/// Onda: número de onda (kx, kz), amplitud, frecuencia y fase.
struct Onda {
    kx: f64,
    kz: f64,
    amp: f64,
    w: f64,
    fase: f64,
}

struct Faro {
    fps: u32,
    /// Celdas por unidad de diseño (`esc_diseno`).
    esc: f64,
    vel: f64,
    estrellas: bool,
    /// Intensidad del deslumbramiento (0 = desactivado).
    deslum: f64,
    semilla: u64,
    /// Umbral tramado del velo por celda (cols*filas), precalculado.
    velo_u: Vec<f64>,
    olas: Vec<Onda>,
    hy: f64,
    cx: f64,
    foco: f64,
    zs: Vec<f64>,
    /// Posición de la linterna en pantalla y profundidad del pie del faro.
    lx: f64,
    ly: f64,
    y_pie: f64,
    /// Roca y torre ya dibujadas (estáticas); tapan el mar.
    fijo: Vec<(u8, u8)>,
    /// Horizonte flotante (reutilizado entre ticks).
    tope: Vec<f64>,
    ys: Vec<f64>,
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

/// Sobreexposición: mezcla "pantalla" de la celda con un brillo `h` (0..1).
/// Con `oculta`, el brillo propio de la celda se atenúa con `h` (la torre se
/// funde con el resplandor). Con `h` alto sustituye también el carácter por el de la rampa densa.
fn quemar(rej: &mut Rejilla, x: i32, y: i32, h: f64, oculta: bool) {
    if x < 0 || y < 0 || x >= rej.cols || y >= rej.filas || h < 0.05 {
        return;
    }
    let (ch, niv) = rej.celdas[(y * rej.cols + x) as usize];
    let mut b0 = niv as f64 / NIVELES as f64;
    if oculta {
        // Objeto sólido: el resplandor lo tapa en proporción a h.
        b0 *= 1.0 - h.min(1.0);
    }
    let nv = 1.0 - (1.0 - b0) * (1.0 - h.min(1.0));
    let nivel = ((nv * NIVELES as f64).round() as u8).clamp(1, NIVELES);
    let ch = if niv == 0 || h > 0.2 {
        MAR[((nv * MAR.len() as f64) as usize).min(MAR.len() - 1)]
    } else {
        ch
    };
    rej.set(x, y, ch, nivel);
}

/// Perfil del promontorio en la columna `x`: (borde superior, borde inferior).
fn perfil_roca(
    sem: u64,
    x: f64,
    xl: f64,
    ancho: f64,
    y_r: f64,
    base: f64,
    esc: f64,
) -> Option<(f64, f64)> {
    let dxn = (x - xl).abs() / ancho;
    if dxn >= 1.0 {
        return None;
    }
    let domo = 1.0 - (1.0 - dxn * dxn).sqrt();
    let suave_s = ruido(sem ^ 0x70, x / esc * 0.07, 2.0) - 0.5;
    let sup = y_r + (base - y_r) * domo + suave_s * 3.0 * esc * (0.2 + dxn);
    let inf = base + 1.0;
    (sup < inf).then_some((sup, inf))
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let vel = num_rango(p, "velocidad", 4.0, 0.0, 60.0, avisos);
    let hor = num_rango(p, "horizonte", 0.55, 0.3, 0.7, avisos);
    let estrellas = bool_param(p, "estrellas", true, avisos);
    let deslum = num_rango(p, "deslumbrar", 1.0, 0.0, 1.0, avisos);
    let lado = texto_param(p, "lado", "derecha", false, avisos);
    let lado = String::from_utf8_lossy(&lado).to_lowercase();
    let der = match lado.as_str() {
        "derecha" => true,
        "izquierda" => false,
        _ => {
            avisos.push("lado: se esperaba \"derecha\" o \"izquierda\", se usa \"derecha\"".into());
            true
        }
    };
    let (cols, filas) = (ctx.cols as f64, ctx.filas as f64);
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
                amp: 0.1 * 4.0 * a,
                w: 0.6 * k.sqrt(),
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
    let cx = cols / 2.0;
    let esc = esc_diseno(ctx.filas);

    // Geometría del faro: centro de celda, pie de la torre y alturas.
    let xl = (cols * if der { 0.75 } else { 0.25 }).floor() + 0.5;
    let y_r = hy + 0.06 * filas;
    let alto = 0.30 * filas;
    let yt = (y_r - alto).round();
    let base = (0.80 * filas).max(y_r + 0.03 * filas).min(0.88 * filas);
    let ancho_roca = (0.17 * cols).max(7.0);
    let ly = yt - 2.0 * esc;

    // Roca y torre (estáticas).
    let mut fj = Rejilla::nueva(ctx.cols, ctx.filas);
    let sem = ctx.semilla;
    for fx in 0..ctx.cols {
        let x = fx as f64 + 0.5;
        let Some((sup, inf)) = perfil_roca(sem, x, xl, ancho_roca, y_r, base, esc) else {
            continue;
        };
        let (fs, fi) = (sup.round() as i32, inf.round() as i32);
        let dxn = (x - xl).abs() / ancho_roca;
        for fy in fs..=fi {
            // Luminancia continua: luz desde arriba, se apaga hacia el mar.
            let dd = (fy - fs) as f64;
            let frac = dd / ((fi - fs) as f64).max(1.0);
            if frac > 0.85 {
                continue;
            }
            let l = (0.04 + 0.20 * (-dd / (2.5 * esc)).exp() + 0.06 * (1.0 - dxn))
                * (1.0 - frac * frac);
            let ramp = b".:-=+";
            let idx = ((l / 0.45 * 4.99) as usize).min(4);
            fj.set(fx, fy, ramp[idx], 1 + (idx / 2) as u8);
        }
    }
    let wb = (0.04 * filas).max(1.7);
    let wt = (0.022 * filas).max(1.2);
    let fy_r = y_r.round() as i32;
    let fy_t = yt as i32;
    let franja = ((fy_r - fy_t) / 6).max(2);
    for fy in fy_t..=fy_r {
        let q = (fy - fy_t) as f64 / (fy_r - fy_t).max(1) as f64;
        let hw = wt + (wb - wt) * q;
        let (ch, niv) = if ((fy - fy_t) / franja) % 2 == 0 {
            (b'#', 5)
        } else {
            (b'=', 3)
        };
        for fx in 0..ctx.cols {
            let dx = fx as f64 + 0.5 - xl;
            if dx.abs() <= hw {
                // Lado opuesto a la luz del haz algo más oscuro.
                let n = if dx > hw - esc && niv > 2 {
                    niv - 1
                } else {
                    niv
                };
                fj.set(fx, fy, ch, n);
            }
        }
    }
    // Ventana iluminada, galería, linterna, techo y pararrayos.
    let xc = xl.floor() as i32;
    fj.set(xc, fy_t + (alto * 0.4) as i32, b'@', 7);
    // Cada celda toma la pieza de su posición en el dibujo de 5x5.
    let r = (3.0 * esc).ceil() as i32;
    for arriba in 0..(5.0 * esc).round() as i32 {
        for dx in -r..=r {
            let col = (f64::from(dx).abs() / esc + 0.49).floor() as i32 * dx.signum();
            let (ch, niv) = match ((f64::from(arriba) / esc) as i32, col) {
                (0, -2..=2) => (b'=', 5),
                (1 | 2, 0) => (b'@', 8),
                (1 | 2, -1 | 1) => (b'|', 4),
                (3, -1) => (b'/', 4),
                (3, 0) => (b'^', 4),
                (3, 1) => (b'\\', 4),
                (4, 0) => (b'!', 4),
                _ => continue,
            };
            fj.set(xc + dx, fy_t - 1 - arriba, ch, niv);
        }
    }

    Box::new(Faro {
        fps: ctx.fps,
        esc: esc_diseno(ctx.filas),
        vel,
        estrellas,
        deslum,
        semilla: sem,
        velo_u: (0..ctx.filas)
            .flat_map(|fy| (0..ctx.cols).map(move |fx| (fx, fy)))
            .map(|(fx, fy)| unitario(hash(sem ^ 0x91, fx as i64, fy as i64, 0)))
            .collect(),
        olas,
        hy,
        cx,
        foco,
        zs,
        lx: xl,
        ly,
        y_pie: y_r,
        fijo: fj.celdas,
        tope: vec![0.0; ctx.cols as usize],
        ys: vec![0.0; ctx.cols as usize],
    })
}

impl Faro {
    /// Haz en el aire: cono proyectado desde la linterna. `s`/`c` = seno y
    /// coseno de su ángulo (c > 0: apunta al espectador).
    fn haz_aereo(&self, rej: &mut Rejilla, s: f64, c: f64) {
        let (cols, filas) = (rej.cols as f64, rej.filas as f64);
        let cp = c.max(0.0).powi(2);
        let vx = s * 0.45 * cols;
        let vy = 0.03 * filas + 0.05 * filas * s.abs() + 0.05 * filas * c.max(0.0);
        let v0 = (vx * vx + vy * vy).sqrt();
        let (dx, dy) = (vx / v0, vy / v0);
        let l = v0.max(0.07 * filas);
        let ganancia = 0.6 + 0.4 * cp;
        let x_ini = ((self.lx - l - 6.0 * self.esc).floor() as i32).max(0);
        let x_fin = ((self.lx + l + 6.0 * self.esc).ceil() as i32).min(rej.cols - 1);
        let y_ini = ((self.ly - l - 6.0 * self.esc).floor() as i32).max(0);
        let y_fin = ((self.ly + l + 6.0 * self.esc).ceil() as i32).min(rej.filas - 1);
        for fy in y_ini..=y_fin {
            for fx in x_ini..=x_fin {
                if self.fijo[(fy * rej.cols + fx) as usize] != VACIA {
                    continue;
                }
                let (rx, ry) = (fx as f64 + 0.5 - self.lx, fy as f64 + 0.5 - self.ly);
                let u = (rx * dx + ry * dy) / l;
                if !(-0.05..=1.0).contains(&u) {
                    continue;
                }
                let u = u.max(0.0);
                let perp = (rx * dy - ry * dx).abs();
                let hw = self.esc * (0.6 + 1.7 * u + 1.8 * cp);
                let e = 1.0 - (perp / hw).powi(2);
                if e <= 0.0 {
                    continue;
                }
                let i = ganancia * e * (1.0 - u).powf(0.6);
                if i < 0.07 {
                    continue;
                }
                let idx = ((i * MAR.len() as f64) as usize).min(MAR.len() - 1);
                subir(rej, fx, fy, MAR[idx], 1 + (i.min(1.0) * 7.0).round() as u8);
            }
        }
    }
}

impl Faro {
    /// Sobreexposición de cámara con intensidad `g` (0..1), compuesta por
    /// encima de todo: velo general, halo radial y rayos de lente. Todo es
    /// función continua de `g`.
    fn deslumbrar(&self, rej: &mut Rejilla, g: f64) {
        if g < 0.002 {
            return;
        }
        let (cols, filas) = (rej.cols, rej.filas);
        // Velo: sube el brillo de toda la escena; el cielo vacío se enciende
        // de forma tramada (umbral por celda) para no aparecer en bloque.
        let velo = 0.06 * g;
        let pre = self.velo_u.len() == (cols * filas) as usize;
        for fy in 0..filas {
            for fx in 0..cols {
                let i = (fy * cols + fx) as usize;
                let u = if pre {
                    self.velo_u[i]
                } else {
                    unitario(hash(self.semilla ^ 0x91, fx as i64, fy as i64, 0))
                };
                if rej.celdas[i].1 > 0 {
                    // Redondeo tramado: celdas del mismo nivel no saltan a la vez.
                    let (ch, niv) = rej.celdas[i];
                    let b = 1.0 - (1.0 - niv as f64 / NIVELES as f64) * (1.0 - velo);
                    let n = ((b * NIVELES as f64 + u - 0.5).round() as u8).clamp(niv, NIVELES);
                    rej.celdas[i] = (ch, n);
                } else if velo > 0.08 * u {
                    rej.set(fx, fy, b'.', 1);
                }
            }
        }
        // Halo: núcleo pequeño saturado y caída tipo 1/(1+(d/s)²) hacia fuera,
        // con una ventana suave que lo funde con la noche sin aro de corte.
        // Las celdas son casi cuadradas (16x16 px en 16:9), distancia euclídea.
        let gs = g.sqrt();
        let sig = (0.1 * filas as f64 * gs).max(1.0);
        let a = 14.0 * g;
        let r = 0.8 * filas as f64 * g.powf(0.75) + 4.0;
        let (ri, r2) = (r.ceil() as i32 + 1, r * r);
        let (lx, ly) = (self.lx.floor() as i32, self.ly.floor() as i32);
        for fy in (ly - ri).max(0)..=(ly + ri).min(filas - 1) {
            for fx in (lx - ri).max(0)..=(lx + ri).min(cols - 1) {
                let (dx, dy) = (fx as f64 + 0.5 - self.lx, fy as f64 + 0.5 - self.ly);
                let d2 = dx * dx + dy * dy;
                let w = 1.0 - d2 / r2;
                if w > 0.0 {
                    let raw = a * w * w / (1.0 + d2 / (sig * sig));
                    let solido = self.fijo[(fy * cols + fx) as usize] != VACIA;
                    // Saturación suave (película quemada), no un recorte duro.
                    quemar(rej, fx, fy, 1.0 - (-raw).exp(), solido);
                }
            }
        }
        // Rayos de lente: horizontal, vertical y diagonales, finos.
        let lg = g.powf(1.3);
        let largo = [0.42 * cols as f64 * lg, 0.5 * filas as f64 * lg];
        let dirs: [(f64, f64, f64); 6] = [
            (1.0, 0.0, largo[0]),
            (-1.0, 0.0, largo[0]),
            (0.0, 1.0, largo[1]),
            (0.0, -1.0, largo[1]),
            (1.0, 1.0, 0.8 * largo[0]),
            (1.0, -1.0, 0.8 * largo[0]),
        ];
        for &(sx, sy, l) in &dirs {
            if l < 2.0 {
                continue;
            }
            // Las diagonales se recorren en ambos sentidos.
            for sg in [1.0, -1.0] {
                if (sx == 0.0 || sy == 0.0) && sg < 0.0 {
                    continue;
                }
                let pasos = l as i32;
                for k in 1..=pasos {
                    let f = 1.0 - k as f64 / l;
                    let h = 1.1 * lg.sqrt() * f.powf(1.3);
                    let (px, py) = (lx + (sg * sx) as i32 * k, ly + (sg * sy) as i32 * k);
                    quemar(rej, px, py, h, false);
                    if sy == 0.0 {
                        quemar(rej, px, py + 1, h * 0.35, false);
                        quemar(rej, px, py - 1, h * 0.35, false);
                    }
                }
            }
        }
    }
}

impl Generador for Faro {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let tr = j as f64 / self.fps as f64;
        // Ritmo del mar y del titileo: escala con la velocidad (tope 3x).
        let ritmo = (self.vel / 4.0).min(3.0);
        let t = tr * ritmo;
        let ang = std::f64::consts::TAU * self.vel / 60.0 * tr;
        let (cols, filas) = (rej.cols, rej.filas);
        rej.limpiar();
        let nc = cols as usize;

        // Estrellas fijas; algunas titilan de forma continua.
        if self.estrellas {
            let tl = t * 0.6;
            let (paso, fr) = (tl.floor() as i64, suave(tl - tl.floor()));
            let lim = (self.hy - 1.0).max(0.0) as i32;
            for fy in 0..lim.min(filas) {
                for fx in 0..cols {
                    let rr = unitario(hash(self.semilla ^ 0x57, fx as i64, fy as i64, 0));
                    if rr >= 0.014 {
                        continue;
                    }
                    if rr < 0.005 {
                        let h =
                            |k: i64| unitario(hash(self.semilla, fx as i64, fy as i64, paso + k));
                        let g = h(0) + (h(1) - h(0)) * fr;
                        // Nunca se apaga: nivel 1 como mínimo, titila hasta 3.
                        let nivel = 1 + (g * 2.99) as u8;
                        rej.set(fx, fy, b'.', nivel);
                    } else {
                        rej.set(fx, fy, if rr < 0.009 { b'.' } else { b'\'' }, 1);
                    }
                }
            }
        }

        // Haces (dirección en el mundo: x = sen, z hacia el espectador = cos).
        let haces = [
            (ang.sin(), ang.cos()),
            (
                (ang + std::f64::consts::PI).sin(),
                (ang + std::f64::consts::PI).cos(),
            ),
        ];

        // Mar: curvas de profundidad con horizonte flotante.
        self.tope.fill(filas as f64);
        for (iz, &z) in self.zs.iter().enumerate() {
            let y0 = self.hy + CAMARA * self.foco / z;
            for fx in 0..nc {
                let x = (fx as f64 + 0.5 - self.cx) / self.foco * z;
                let mut h = 0.0;
                for o in &self.olas {
                    h += o.amp * (o.kx * x + o.kz * z + o.w * t + o.fase).sin();
                }
                self.ys[fx] = y0 - h * self.foco / z;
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
                let ch = if curv > 0.4 {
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
                let mut f = 0.08 + 0.2 * cerca * cerca + if curv > 0.4 { 0.1 } else { 0.0 };
                // Haz sobre el agua: franja desde el pie del faro.
                let (rx, rz) = (fx as f64 + 0.5 - self.lx, (fila - self.y_pie) * 1.5);
                let alcance = ALCANCE * cols as f64;
                let mut lit: f64 = 0.0;
                for &(s, c) in &haces {
                    let along = rx * s + rz * c;
                    if along < -0.5 || along > alcance {
                        continue;
                    }
                    let perp = (rx * c - rz * s).abs();
                    let w = 3.0 * self.esc + 0.15 * along.max(0.0);
                    let e = 1.0 - (perp / w).powi(2);
                    if e > 0.0 {
                        let g = 0.75 + 0.25 * c.max(0.0).powi(2);
                        lit = lit.max(g * e.sqrt() * (1.0 - along.max(0.0) / alcance).powf(0.6));
                    }
                }
                if lit > 0.0 {
                    f = f.max(0.2 + 0.8 * lit);
                }
                let nivel = 1 + (f.clamp(0.0, 1.0) * (NIVELES - 1) as f64).round() as u8;
                rej.set(fx as i32, fila as i32, ch, nivel.min(NIVELES));
            }
        }

        // Roca, torre y linterna tapan el mar.
        for (d, &c) in rej.celdas.iter_mut().zip(&self.fijo) {
            if c != VACIA {
                *d = c;
            }
        }

        // Haces en el aire y destello cuando apuntan de frente.
        for &(s, c) in &haces {
            self.haz_aereo(rej, s, c);
        }
        let flash = ang.cos().abs().powi(8);
        let rg = self.esc * (1.5 + 8.0 * flash);
        let (x_ini, x_fin) = (
            (self.lx - rg - 1.0).floor() as i32,
            (self.lx + rg + 1.0).ceil() as i32,
        );
        let (y_ini, y_fin) = (
            (self.ly - rg - 1.0).floor() as i32,
            (self.ly + rg + 1.0).ceil() as i32,
        );
        for fy in y_ini.max(0)..=y_fin.min(filas - 1) {
            for fx in x_ini.max(0)..=x_fin.min(cols - 1) {
                if self.fijo[(fy * cols + fx) as usize] != VACIA {
                    continue;
                }
                let (dx, dy) = (fx as f64 + 0.5 - self.lx, fy as f64 + 0.5 - self.ly);
                let d = (dx * dx + dy * dy).sqrt();
                if d >= rg {
                    continue;
                }
                let i = (1.0 - d / rg).powi(2) * (0.25 + 0.65 * flash);
                if i < 0.07 {
                    continue;
                }
                let idx = ((i * 6.0) as usize).min(4);
                subir(rej, fx, fy, MAR[idx], 1 + (i.min(1.0) * 7.0).round() as u8);
            }
        }

        // Deslumbramiento: cámara en +z; el haz que mira al espectador tiene
        // cos = 1 (el dibujado pasa "de frente", vx = 0). Al ser opuestos,
        // |cos| cubre ambos (dos veces por vuelta).
        if self.deslum > 0.0 {
            // Con giro rápido el destello se atenúa (4 vueltas/min = defecto)
            // para que nunca parpadee como un estroboscopio.
            let atenua = (4.0 / self.vel.max(1e-9)).min(1.0);
            let g = ang.cos().abs().powi(LOBULO) * self.deslum * atenua;
            self.deslumbrar(rej, g);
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

    fn gen_fps(fps: u32, src: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps,
        };
        nuevo(&src.parse().unwrap(), &ctx, &mut Vec::new())
    }

    /// Máximo de fracción de celdas cambiadas entre ticks consecutivos al
    /// recorrer `segs` segundos a `fps`.
    fn max_cambio(fps: u32, src: &str, segs: u32) -> f64 {
        let mut g = gen_fps(fps, src);
        let (mut a, mut b) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        let mut max = 0.0f64;
        g.calcular(0, &mut a);
        for j in 1..=(segs * fps) as i64 {
            g.calcular(j, &mut b);
            let n = a
                .celdas
                .iter()
                .zip(&b.celdas)
                .filter(|(x, y)| x != y)
                .count();
            max = max.max(n as f64 / a.celdas.len() as f64);
            std::mem::swap(&mut a, &mut b);
        }
        max
    }

    #[test]
    fn sin_saltos_entre_ticks() {
        // Sin deslumbramiento: solo mar y estrellas (máximo real ~4 %).
        let m = max_cambio(15, "deslumbrar = 0.0", 40);
        assert!(m < 0.10, "máximo de celdas cambiadas por tick: {m}");
    }

    /// Prueba de escala: una vuelta completa a 15 fps y a 60 fps. Un cambio
    /// gradual reparte su variación en 4x más ticks (el pico por tick baja
    /// ~4x); un salto real no baja al subir los fps.
    #[test]
    fn deslumbramiento_gradual_en_una_vuelta() {
        let m1 = max_cambio(15, "", 15);
        let m4 = max_cambio(60, "", 15);
        eprintln!("faro: pico por tick {m1:.4} a 15 fps, {m4:.4} a 60 fps");
        assert!(m1 < 0.25, "máximo a 15 fps: {m1}");
        assert!(m1 > 2.5 * m4, "salto: {m1} a 15 fps vs {m4} a 60 fps");
    }

    /// Con giro rápido el deslumbramiento se atenúa: nada de estroboscopio.
    #[test]
    fn giro_rapido_no_destella() {
        let m = max_cambio(15, "velocidad = 60.0", 4);
        assert!(m < 0.20, "máximo a 60 vueltas/min: {m}");
    }

    #[test]
    fn deslumbramiento_tapa_la_torre_y_cero_lo_desactiva() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let mk = |src: &str, av: &mut Vec<String>| nuevo(&src.parse().unwrap(), &ctx, av);
        let (mut con, mut sin) = (
            mk("", &mut Vec::new()),
            mk("deslumbrar = 0.0", &mut Vec::new()),
        );
        let (mut rc, mut rs) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        // Pico: ang = 0 (j = 0). Lejos del pico: cuarto de vuelta (j = 56,
        // pues una vuelta dura 225 ticks a 4 vueltas/min y 15 fps).
        con.calcular(0, &mut rc);
        sin.calcular(0, &mut rs);
        let dens = |r: &Rejilla| r.celdas.iter().filter(|c| c.1 >= NIVELES - 1).count();
        assert!(
            dens(&rc) > dens(&rs) + 400,
            "{} vs {}",
            dens(&rc),
            dens(&rs)
        );
        con.calcular(56, &mut rc);
        sin.calcular(56, &mut rs);
        assert_eq!(rc.celdas, rs.celdas, "sin deslumbramiento fuera del pico");
        let mut av = Vec::new();
        mk("deslumbrar = 3.0", &mut av);
        assert!(av.iter().any(|m| m.contains("deslumbrar")), "{av:?}");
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
                "velocidad = 60.0\nhorizonte = 0.7\nlado = \"izquierda\"\nestrellas = false",
                "velocidad = 0.0\nhorizonte = 0.3\nlado = \"x\"",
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
        let mut g = gen();
        let mut r = Rejilla::nueva(120, 68);
        let t0 = std::time::Instant::now();
        for j in 0..300 {
            g.calcular(j, &mut r);
        }
        eprintln!("faro: {:?} por tick", t0.elapsed() / 300);
        // Pico del deslumbramiento (haz de frente: ang = 0 a vueltas enteras).
        let t0 = std::time::Instant::now();
        for _ in 0..300 {
            g.calcular(0, &mut r);
        }
        eprintln!("faro (pico): {:?} por tick", t0.elapsed() / 300);
    }
}
