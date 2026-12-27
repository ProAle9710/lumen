//! Modo `velero`: un velero que se mece sobre las olas bajo la luna llena. El
//! mar usa las curvas de profundidad de `faro`; la luna deja un reflejo
//! vertical que tiembla en el agua y, de vez en cuando, cruza una estrella
//! fugaz que aparece y se desvanece. Función pura del tick, sin estado.

use super::{
    bool_param, curvas_mar, esc_diseno, hash, num_rango, ruido, suave, sumar_onda, texto_param,
    unitario, ComunCtx, Generador, Rejilla, NIVELES, VACIA,
};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["velocidad", "horizonte", "lado", "estrellas", "fugaces"];

/// Altura de la cámara sobre el agua y curvas de profundidad (con 68 filas).
const CAMARA: f64 = 3.0;
const CURVAS: usize = 34;
const Z_LEJOS: f64 = 70.0;
const RAMPA: &[u8] = b".:-=+*#@";
/// Duración de cada ventana de estrella fugaz (en unidades de tiempo).
const VENTANA: f64 = 9.0;

/// Onda: número de onda (kx, kz), amplitud, frecuencia y fase.
struct Onda {
    kx: f64,
    kz: f64,
    amp: f64,
    w: f64,
    fase: f64,
}

struct Velero {
    fps: u32,
    /// Celdas por unidad de diseño (`esc_diseno`).
    esc: f64,
    vel: f64,
    estrellas: bool,
    fugaces: bool,
    semilla: u64,
    olas: Vec<Onda>,
    hy: f64,
    cx: f64,
    foco: f64,
    zs: Vec<f64>,
    /// Luna: centro y radio.
    mx: f64,
    my: f64,
    mr: f64,
    /// Barco: columna del pivote, fila de la línea de flotación en calma,
    /// profundidad en el mundo y sentido de la proa (+1 derecha, -1 izquierda).
    bx: f64,
    by: f64,
    bz: f64,
    sentido: f64,
    /// Medidas del barco: eslora, mástil, francobordo, calado y arrufo.
    eslora: f64,
    mastil: f64,
    franco: f64,
    calado: f64,
    arrufo: f64,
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

/// Carácter y nivel de una luminancia 0..1 (la rampa de ocho pasos).
fn por_luz(l: f64) -> (u8, u8) {
    let i = ((l.clamp(0.0, 0.999)) * RAMPA.len() as f64) as usize;
    (RAMPA[i], 1 + i as u8)
}

/// Coordenadas baricéntricas de `p` en el triángulo `a`,`b`,`c` si está dentro.
fn triangulo(
    p: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let d = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
    if d.abs() < 1e-9 {
        return None;
    }
    let wa = ((b.1 - c.1) * (p.0 - c.0) + (c.0 - b.0) * (p.1 - c.1)) / d;
    let wb = ((c.1 - a.1) * (p.0 - c.0) + (a.0 - c.0) * (p.1 - c.1)) / d;
    let wc = 1.0 - wa - wb;
    (wa >= 0.0 && wb >= 0.0 && wc >= 0.0).then_some((wa, wb, wc))
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let vel = num_rango(p, "velocidad", 1.0, 0.0, 4.0, avisos);
    let hor = num_rango(p, "horizonte", 0.58, 0.3, 0.7, avisos);
    let estrellas = bool_param(p, "estrellas", true, avisos);
    let fugaces = bool_param(p, "fugaces", true, avisos);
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

    // La luna ocupa el lado contrario al barco, que navega hacia ella.
    let mx = (cols * if der { 0.28 } else { 0.72 }).floor() + 0.5;
    let mr = (0.085 * filas).max(2.0);
    let my = (hy * 0.40).max(mr + 1.0);
    let bx = (cols * if der { 0.66 } else { 0.34 }).floor() + 0.5;
    let by = hy + 0.22 * (filas - hy);
    let bz = (CAMARA * foco / (by - hy).max(1.0)).max(z_cerca);

    Box::new(Velero {
        fps: ctx.fps,
        esc: esc_diseno(ctx.filas),
        vel,
        estrellas,
        fugaces,
        semilla: ctx.semilla,
        olas,
        hy,
        cx,
        foco,
        zs,
        mx,
        my,
        mr,
        bx,
        by,
        bz,
        sentido: if der { -1.0 } else { 1.0 },
        eslora: 0.40 * filas,
        mastil: 0.30 * filas,
        franco: 0.055 * filas,
        calado: 0.06 * filas,
        arrufo: 0.04 * filas,
        tope: vec![0.0; ctx.cols as usize],
        ys: vec![0.0; ctx.cols as usize],
    })
}

impl Velero {
    /// Altura del agua en el mundo (x, z) en el instante `t`.
    fn altura(&self, x: f64, z: f64, t: f64) -> f64 {
        self.olas
            .iter()
            .map(|o| o.amp * (o.kx * x + o.kz * z + o.w * t + o.fase).sin())
            .sum()
    }

    /// Luna llena: halo suave, disco con limbo oscurecido y mares.
    fn luna(&self, rej: &mut Rejilla) {
        let (r, ext) = (self.mr, self.mr * 3.2);
        let (x0, x1) = ((self.mx - ext) as i32, (self.mx + ext) as i32 + 1);
        let (y0, y1) = ((self.my - ext) as i32, (self.my + ext) as i32 + 1);
        for fy in y0.max(0)..=y1.min(rej.filas - 1) {
            for fx in x0.max(0)..=x1.min(rej.cols - 1) {
                if fy as f64 >= self.hy {
                    continue;
                }
                let (dx, dy) = (fx as f64 + 0.5 - self.mx, fy as f64 + 0.5 - self.my);
                let d = (dx * dx + dy * dy).sqrt();
                if d < r + 0.3 {
                    let q = (d / r).min(1.0);
                    let limbo = 0.78 + 0.22 * (1.0 - q * q).max(0.0).sqrt();
                    let mares = ruido(
                        self.semilla ^ 0x4c,
                        fx as f64 / self.esc * 0.22,
                        fy as f64 / self.esc * 0.22,
                    );
                    let mut l = limbo + 0.06 - 0.22 * (mares - 0.45).max(0.0) * 2.0;
                    // Borde suavizado.
                    l -= ((d - (r - 0.5)) / 0.8).clamp(0.0, 1.0) * 0.45;
                    let (ch, niv) = por_luz(l);
                    rej.set(fx, fy, ch, niv.max(3));
                } else {
                    let i = 0.5 * (-(d - r) / (0.5 * r)).exp();
                    if i < 0.07 {
                        continue;
                    }
                    let idx = ((i * 8.0) as usize).min(2);
                    subir(rej, fx, fy, RAMPA[idx], 1 + (i * 5.0) as u8);
                }
            }
        }
    }

    /// Reflejo lunar en la fila `fila`: intensidad 0..1 en la columna `fx`.
    fn reflejo(&self, fx: f64, fila: f64, t: f64) -> f64 {
        let q = ((fila - self.hy) / (rej_alto(self.hy, self.foco) - self.hy)).clamp(0.0, 1.0);
        // Ondas medidas en unidades de diseño, no en celdas.
        let (xu, yu) = (fx / self.esc, fila / self.esc);
        // Temblor lateral suave de cada fila.
        let temblor = 1.3 * (0.8 * yu + 1.1 * t).sin() + 0.8 * (1.9 * yu - 1.7 * t).sin();
        let dx = fx - self.mx + self.esc * temblor * (0.4 + q);
        let ancho = self.mr * (0.45 + 0.9 * q);
        let env = (-(dx / ancho).powi(2)).exp() * (1.0 - 0.45 * q);
        if env < 0.02 {
            return 0.0;
        }
        let g = 0.5
            + 0.25 * (0.8 * xu + 1.9 * t + 1.7 * yu).sin()
            + 0.25 * (1.9 * xu - 1.3 * t + 0.6 * yu).sin();
        env * g
    }

    /// Barco: casco, mástil, botavara, mayor y foque, con luz en el tope.
    fn barco(&self, rej: &mut Rejilla, t: f64) {
        let xw = (self.bx - self.cx) / self.foco * self.bz;
        let h = self.altura(xw, self.bz, t);
        let paso = 2.5;
        let dh = self.altura(xw + paso, self.bz, t) - self.altura(xw - paso, self.bz, t);
        let esc = self.foco / self.bz;
        // Subida y bajada con la ola, cabeceo con su pendiente y bamboleo lento.
        let py = self.by - 1.6 * h * esc;
        let ang =
            (0.9 * dh / (2.0 * paso) * esc).clamp(-0.13, 0.13) + 0.035 * (0.5 * t + 0.7).sin();
        let (sa, ca) = ang.sin_cos();
        let (hl, alto) = (self.eslora / 2.0, self.mastil);
        let mu = 0.06 * hl;
        // Jarcia y luz: medidas de diseño pasadas a celdas.
        let u = self.esc;
        let mayor = (
            (mu - 0.9 * u, 4.6 * u),
            (mu - 0.9 * u, alto - 0.5 * u),
            (mu - 0.9 * u - 0.46 * self.eslora, 5.0 * u),
        );
        let foque = (
            (mu + 0.9 * u, alto * 0.9),
            (hl * 0.96, self.franco + self.arrufo + 1.8 * u),
            (mu + 0.9 * u, 5.4 * u),
        );
        let ext = hl * 1.1 + 2.0;
        let (x0, x1) = ((self.bx - ext) as i32, (self.bx + ext) as i32 + 1);
        let (y0, y1) = (
            (py - alto - 6.0 * u) as i32,
            (py + self.calado + 4.0 * u) as i32 + 1,
        );
        for fy in y0.max(0)..=y1.min(rej.filas - 1) {
            for fx in x0.max(0)..=x1.min(rej.cols - 1) {
                let (rx, ry) = (fx as f64 + 0.5 - self.bx, py - fy as f64 - 0.5);
                let lu = self.sentido * (rx * ca + ry * sa);
                let lv = -rx * sa + ry * ca;
                let mut celda = None;
                // Casco.
                let tt = lu / hl;
                if tt.abs() <= 1.0 {
                    let cima =
                        self.franco + self.arrufo * (0.4 * tt * tt + 0.6 * tt.max(0.0).powi(3));
                    let q = (1.0 - tt * tt).max(0.0).powf(0.6);
                    let fondo = if tt >= 0.0 {
                        -self.calado * q
                    } else {
                        -self.calado * (0.25 + 0.75 * q)
                    };
                    if lv <= cima && lv >= fondo {
                        let w = (cima - lv) / (cima - fondo).max(0.5);
                        let mut l = 0.88 - 0.40 * w;
                        if (0.14..0.30).contains(&w) {
                            l = 0.97;
                        }
                        if lv < 0.0 {
                            l *= 0.72;
                        }
                        let (ch, niv) = por_luz(l);
                        celda = Some((ch, niv.max(3)));
                    }
                }
                // Mástil, botavara y velas.
                if (lu - mu).abs() <= 0.7 * u && (0.0..=alto).contains(&lv) {
                    celda = Some((b'|', 6));
                }
                if (3.9 * u..=4.7 * u).contains(&lv) && lu < mu && lu > mu - 0.5 * self.eslora {
                    celda = Some((b'=', 4));
                }
                let pt = (lu, lv);
                if let Some((wa, wb, wc)) = triangulo(pt, mayor.0, mayor.1, mayor.2) {
                    // Barriga de la vela: más clara hacia el centro, y costuras.
                    let mut l = 0.30 + 0.50 * (wa * 0.8 + wc * 0.9 + wb * 0.5);
                    l += 0.12 * (1.0 - (2.0 * wc - 0.4).abs().min(1.0));
                    if ((lv / u - 4.6) / 3.4).fract() < 0.22 {
                        l -= 0.14;
                    }
                    celda = Some(por_luz(l));
                } else if let Some((wa, wb, wc)) = triangulo(pt, foque.0, foque.1, foque.2) {
                    let mut l = 0.26 + 0.42 * (wa * 0.6 + wb * 0.3 + wc * 0.9);
                    if ((lv / u - 5.4) / 3.0).fract() < 0.22 {
                        l -= 0.12;
                    }
                    celda = Some(por_luz(l));
                }
                if let Some((ch, niv)) = celda {
                    rej.set(fx, fy, ch, niv);
                }
            }
        }
        // Luz del tope del mástil: pulsa muy despacio.
        let (lu, lv) = (mu * self.sentido, alto + u);
        let (lx, ly) = (self.bx + lu * ca - lv * sa, py - (lu * sa + lv * ca));
        let pulso = 0.85 + 0.15 * (1.3 * t).sin();
        let rg = 3.2 * u;
        for fy in ((ly - rg) as i32 - 1)..=((ly + rg) as i32 + 1) {
            for fx in ((lx - rg) as i32 - 1)..=((lx + rg) as i32 + 1) {
                let (dx, dy) = (fx as f64 + 0.5 - lx, fy as f64 + 0.5 - ly);
                let d = (dx * dx + dy * dy).sqrt();
                if d >= rg {
                    continue;
                }
                let i = (1.0 - d / rg).powi(2) * pulso;
                if i < 0.07 {
                    continue;
                }
                let (ch, niv) = if i > 0.6 {
                    (b'@', 8)
                } else {
                    (RAMPA[((i * 8.0) as usize).min(4)], 1 + (i * 6.0) as u8)
                };
                subir(rej, fx, fy, ch, niv);
            }
        }
    }

    /// Estrella fugaz de la ventana actual: aparece, cruza y se desvanece.
    fn fugaz(&self, rej: &mut Rejilla, t: f64) {
        let ventana = (t / VENTANA).floor();
        let local = t - ventana * VENTANA;
        let v = ventana as i64;
        let a = |k: i64| unitario(hash(self.semilla ^ 0xf6, v, k, 7));
        if a(0) > 0.55 {
            return;
        }
        let dur = 1.5 + a(1);
        let ini = 0.5 + a(2) * (VENTANA - dur - 1.0);
        let u = (local - ini) / dur;
        if !(0.0..1.0).contains(&u) {
            return;
        }
        let (cols, cielo) = (rej.cols as f64, self.hy);
        let sgn = if a(3) < 0.5 { 1.0 } else { -1.0 };
        let ang = f64::to_radians(14.0 + 26.0 * a(4));
        let (dx, dy) = (sgn * ang.cos(), ang.sin());
        let largo = 0.30 * cols;
        let (x0, y0) = (cols * (0.15 + 0.7 * a(5)), cielo * (0.04 + 0.30 * a(6)));
        let env = (std::f64::consts::PI * u).sin().powf(0.7);
        let cola = 0.13 * cols;
        let recorrido = largo * u;
        let ch = if dy < 0.4 * dx.abs() {
            b'-'
        } else if dx > 0.0 {
            b'\\'
        } else {
            b'/'
        };
        const N: usize = 18;
        for k in 0..N {
            let dk = k as f64 / N as f64 * cola;
            if dk > recorrido {
                break;
            }
            let b = env * (1.0 - k as f64 / N as f64).powf(1.3);
            if b < 0.08 {
                continue;
            }
            let (px, py) = (x0 + dx * (recorrido - dk), y0 + dy * (recorrido - dk));
            if py >= cielo - 1.0 {
                continue;
            }
            let (c, niv) = if k == 0 {
                (b'*', 1 + (b * 7.0).round() as u8)
            } else {
                (ch, 1 + (b * 6.0).round() as u8)
            };
            subir(rej, px.floor() as i32, py.floor() as i32, c, niv);
        }
    }
}

/// Fila inferior de referencia para normalizar la profundidad del reflejo.
fn rej_alto(hy: f64, foco: f64) -> f64 {
    hy + foco * 0.5 + 8.0
}

impl Generador for Velero {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let tr = j as f64 / self.fps as f64;
        let t = tr * self.vel;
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
                        rej.set(fx, fy, b'.', 1 + (g * 2.99) as u8);
                    } else {
                        rej.set(fx, fy, if rr < 0.009 { b'.' } else { b'\'' }, 1);
                    }
                }
            }
        }

        self.luna(rej);

        // Mar: curvas de profundidad con horizonte flotante.
        self.tope.fill(filas as f64);
        for (iz, &z) in self.zs.iter().enumerate() {
            let y0 = self.hy + CAMARA * self.foco / z;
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
                let rf = if (fx as f64 - self.mx).abs() < self.mr * 3.6 {
                    self.reflejo(fx as f64 + 0.5, fila, t)
                } else {
                    0.0
                };
                if rf > 0.05 {
                    f = f.max(0.3 + 0.9 * rf);
                }
                let nivel = 1 + (f.clamp(0.0, 1.0) * (NIVELES - 1) as f64).round() as u8;
                rej.set(fx as i32, fila as i32, ch, nivel.min(NIVELES));
            }
        }

        // Destellos del reflejo también entre las curvas.
        let ancho = (self.mr * 2.6) as i32;
        let (x0, x1) = (self.mx as i32 - ancho, self.mx as i32 + ancho);
        for fy in (self.hy as i32 + 1)..filas {
            for fx in x0.max(0)..=x1.min(cols - 1) {
                if rej.celdas[(fy * cols + fx) as usize] != VACIA {
                    continue;
                }
                let i = self.reflejo(fx as f64 + 0.5, fy as f64 + 0.5, t);
                let i = i * 1.5;
                if i < 0.12 {
                    continue;
                }
                let idx = ((i * 6.0) as usize).min(3);
                subir(rej, fx, fy, b".:-="[idx], 1 + (i.min(1.0) * 6.0) as u8);
            }
        }

        self.barco(rej, t);
        if self.fugaces {
            self.fugaz(rej, t);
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

    /// Con celdas la mitad de grandes el barco es el mismo: las velas no
    /// bajan sobre el casco (se compara la zona del barco, sobre el agua).
    #[test]
    fn mismo_barco_al_doble_de_resolucion() {
        let dibujar = |cols: i32, filas: i32| {
            let ctx = ComunCtx {
                cols,
                filas,
                semilla: 7,
                fps: 15,
            };
            let p = "estrellas = false\nfugaces = false".parse().unwrap();
            let mut r = Rejilla::nueva(cols, filas);
            nuevo(&p, &ctx, &mut Vec::new()).calcular(0, &mut r);
            r
        };
        let (a, b) = (dibujar(120, 68), dibujar(240, 136));
        let (mut distintas, mut visibles) = (0, 0);
        for y in 18..42 {
            for x in 62..96 {
                let va = i32::from(a.celdas[(y * 120 + x) as usize].1);
                let vb = i32::from(b.celdas[(y * 2 * 240 + x * 2) as usize].1);
                visibles += i32::from(va > 0);
                distintas += i32::from((va - vb).abs() > 2);
            }
        }
        assert!(visibles > 150, "visibles: {visibles}");
        assert!(
            distintas * 100 < visibles * 15,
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
            vis > 100 && vis < ra.celdas.len() * 3 / 4,
            "visibles: {vis}"
        );
        assert_eq!(ra.celdas[0].1, 0);
    }

    /// Máximo de fracción de celdas cambiadas entre ticks consecutivos al
    /// recorrer `segs` segundos a `fps` (todos los ticks, incluidas las
    /// estrellas fugaces del intervalo).
    fn max_cambio(fps: u32, segs: u32) -> f64 {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps,
        };
        let mut g = nuevo(&toml::Table::new(), &ctx, &mut Vec::new());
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
        // 200 s a 15 fps (3000 ticks, con varias estrellas fugaces). Máximo
        // real ~3 %. La escala (15 vs 60 fps) separa un cambio gradual de un
        // salto: el pico por tick debe bajar al subir los fps.
        let m1 = max_cambio(15, 200);
        let m4 = max_cambio(60, 200);
        eprintln!("velero: pico por tick {m1:.4} a 15 fps, {m4:.4} a 60 fps");
        assert!(m1 < 0.08, "máximo a 15 fps: {m1}");
        assert!(m1 > 2.5 * m4, "salto: {m1} a 15 fps vs {m4} a 60 fps");
    }

    #[test]
    fn fugaz_aparece_y_se_desvanece() {
        // Con fugaces desactivadas hay menos celdas que con ellas en algún tick.
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let sin: toml::Table = "fugaces = false".parse().unwrap();
        let (mut a, mut b) = (
            nuevo(&toml::Table::new(), &ctx, &mut Vec::new()),
            nuevo(&sin, &ctx, &mut Vec::new()),
        );
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        let mut hubo = false;
        for j in 0..3000 {
            a.calcular(j, &mut ra);
            b.calcular(j, &mut rb);
            hubo |= ra.celdas != rb.celdas;
        }
        assert!(hubo, "no apareció ninguna estrella fugaz");
    }

    #[test]
    fn parametros_invalidos_avisan() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 1,
            fps: 15,
        };
        let p: toml::Table = "lado = \"x\"\nhorizonte = 9.0\nestrellas = 3\nfugaces = \"si\""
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
                "velocidad = 4.0\nhorizonte = 0.7\nlado = \"izquierda\"\nestrellas = false",
                "velocidad = 0.0\nhorizonte = 0.3\nlado = \"x\"\nfugaces = false",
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
        eprintln!("velero: {:?} por tick", t0.elapsed() / 300);
    }
}
