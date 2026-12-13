//! Modo `fuego`: fogata o franja de llamas que suben desde abajo y parpadean.
//! Función pura del tick: ruido fractal desplazado hacia arriba con el tiempo,
//! modulado por un perfil que se apaga con la altura y hacia los lados.

use super::{
    fractal, hash, mezcla, num_rango, ruido, suave, texto_param, unitario, ComunCtx, Generador,
    Rejilla, NIVELES,
};
use std::f64::consts::TAU;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["ancho", "altura", "velocidad", "chispas", "rampa", "base"];

const RAMPA_FUEGO: &str = " .:'+*#%@";
/// Valor en [0, 1) independiente derivado de un hash y un índice.
fn unit2(h: u64, k: u64) -> f64 {
    unitario(mezcla(h ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
}

/// Número de chispas simultáneas.
const CHISPAS: i64 = 14;

struct Fuego {
    fps: u32,
    semilla: u64,
    ancho: f64,
    altura: f64,
    /// Fracción del alto donde se apoyan los leños.
    base: f64,
    vel: f64,
    chispas: bool,
    rampa: Vec<u8>,
}

/// Lee un booleano; si no lo es, avisa y usa el valor por defecto.
fn bool_param(p: &toml::Table, clave: &str, defecto: bool, avisos: &mut Vec<String>) -> bool {
    match p.get(clave) {
        None => defecto,
        Some(v) => v.as_bool().unwrap_or_else(|| {
            avisos.push(format!("{clave}: se esperaba true/false, se usa {defecto}"));
            defecto
        }),
    }
}

/// Rampa del usuario; con menos de 2 caracteres no hay gradación y se avisa.
fn rampa_valida(p: &toml::Table, avisos: &mut Vec<String>) -> Vec<u8> {
    let r = texto_param(p, "rampa", RAMPA_FUEGO, true, avisos);
    if r.len() < 2 {
        avisos.push(format!(
            "rampa: necesita al menos 2 caracteres, se usa \"{RAMPA_FUEGO}\""
        ));
        return RAMPA_FUEGO.bytes().collect();
    }
    r
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    Box::new(Fuego {
        fps: ctx.fps,
        semilla: ctx.semilla,
        ancho: num_rango(p, "ancho", 0.35, 0.05, 1.0, avisos),
        altura: num_rango(p, "altura", 0.45, 0.05, 1.0, avisos),
        base: num_rango(p, "base", 0.78, 0.3, 1.0, avisos),
        vel: num_rango(p, "velocidad", 1.0, 0.0, 10.0, avisos),
        chispas: bool_param(p, "chispas", true, avisos),
        rampa: rampa_valida(p, avisos),
    })
}

impl Generador for Fuego {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let ts = j as f64 / self.fps as f64 * self.vel;
        let (cols, filas) = (rej.cols, rej.filas);
        rej.limpiar();
        // Última fila de la fogata (brasas); por debajo no se dibuja nada.
        let fondo = ((self.base * filas as f64).round() as i32 - 1).clamp(4, filas - 1);
        // La llama nace sobre los leños (2 filas) y llega a `altura`, sin salirse por arriba.
        let base = fondo - 2;
        let hmax = (self.altura * filas as f64).max(4.0).min(base as f64);
        let semi = self.ancho * cols as f64 / 2.0;
        let centro = cols as f64 / 2.0;
        let n = self.rampa.len();
        let fila_ini = (base as f64 - hmax).ceil().max(0.0) as i32;
        let parpadeo = 1.0 + 0.05 * (ts * 9.0).sin() + 0.03 * (ts * 5.3 + 1.0).sin();

        for fy in fila_ini..=base {
            let h = (base - fy) as f64 + 0.5;
            let u = h / hmax;
            if u >= 1.0 {
                continue;
            }
            // Todo el cuerpo se mece, más cuanto más arriba.
            let sway = (ruido(self.semilla ^ 0x11, h * 0.08, ts * 0.6) - 0.5) * 12.0 * u.powf(1.3);
            // Ancho gaussiano que se estrecha con la altura.
            let w = (semi * 0.75 * (1.0 - 0.55 * u)).max(1.0);
            let ventana = (w * 2.6) as i32;
            let x_ini = ((centro + sway) as i32 - ventana).max(0);
            let x_fin = ((centro + sway) as i32 + ventana).min(cols - 1);
            for fx in x_ini..=x_fin {
                let dx = fx as f64 + 0.5 - centro - sway;
                let dn = dx / w;
                let g = (-2.2 * dn * dn).exp();
                if g < 0.03 {
                    continue;
                }
                // Ruido que sube con el tiempo: deforma el borde.
                let r = fractal(
                    self.semilla,
                    fx as f64 * 0.17 - sway * 0.12,
                    fy as f64 * 0.085 + ts * 0.9,
                );
                // Altura local de cada lengua: varía con x y con el tiempo.
                let lt = 0.35
                    + 1.1 * fractal(self.semilla ^ 0x77, fx as f64 * 0.27 - sway * 0.2, ts * 0.8);
                let env = (1.0 - u / lt).max(0.0).powf(1.0);
                let e = (g * env * (0.75 + 0.7 * r) * parpadeo) * 1.15 - 0.03;
                if e <= 0.05 {
                    continue;
                }
                let idx = ((e.min(1.0).powf(0.9) * (n - 1) as f64).round() as usize).min(n - 1);
                if idx == 0 && self.rampa[0] == b' ' {
                    continue;
                }
                let nivel = 1 + (idx * (NIVELES as usize - 1) / (n - 1).max(1)) as u8;
                rej.set(fx, fy, self.rampa[idx], nivel);
            }
        }

        // Leños y brasas que titilan.
        let mitad = (semi * 0.6).max(3.0);
        let (x0, x1) = (
            (centro - mitad).max(0.0) as i32,
            (centro + mitad).min(cols as f64 - 1.0) as i32,
        );
        for x in x0..=x1 {
            rej.set(x, fondo - 1, b"_/\\_"[(x - x0).rem_euclid(4) as usize], 3);
            // Titileo continuo: interpola entre hashes de instantes vecinos.
            let tt = ts * 4.0;
            let i0 = tt.floor();
            let v = |k: f64| unitario(hash(self.semilla, x as i64, k as i64, -9));
            let br = v(i0) + (v(i0 + 1.0) - v(i0)) * suave(tt - i0);
            let c = match hash(self.semilla, x as i64, -13, 0) % 3 {
                0 => b'*',
                1 => b'o',
                _ => b'=',
            };
            let nv = 1 + (br * 6.0) as u8;
            rej.set(x, fondo, c, nv);
        }

        if self.chispas {
            let alto_vuelo = hmax * 1.35;
            for id in 0..CHISPAS {
                let dur = 2.2 + 2.0 * unitario(hash(self.semilla, id, -1, 0));
                let fase = ts / dur + unitario(hash(self.semilla, id, -2, 0));
                let ciclo = fase.floor();
                let f = fase - ciclo;
                let h0 = hash(self.semilla, id, ciclo as i64, 1);
                let x0 = centro + (unitario(h0) - 0.5) * 2.0 * semi.min(centro) * 0.8;
                let deriva = (unit2(h0, 7) - 0.5) * 6.0;
                let x = x0 + deriva * f + (f * TAU * 1.5 + unit2(h0, 13) * TAU).sin() * 1.5;
                let y = fondo as f64 - f * alto_vuelo - 1.0;
                // Aparece y se apaga suavemente.
                let br = (f * std::f64::consts::PI).sin().sqrt() * (1.0 - f);
                let nivel = (1.0 + br * 4.0 * 1.6).min(5.0) as u8;
                let ch = if f < 0.6 { b'*' } else { b'.' };
                let (cx, cy) = (x.floor() as i32, y.floor() as i32);
                // No pisar las llamas más densas.
                if cx >= 0 && cx < cols && cy >= 0 && cy < filas {
                    let i = (cy * cols + cx) as usize;
                    if rej.celdas[i].1 < nivel {
                        rej.set(cx, cy, ch, nivel);
                    }
                }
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

    fn gen_con(extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 7,
            fps: 15,
        };
        let t: toml::Table = extra.parse().unwrap();
        nuevo(&t, &ctx, &mut Vec::new())
    }

    fn comprobar(extra: &str) {
        let (mut a, mut b) = (gen_con(extra), gen_con(extra));
        let (mut ra, mut rb) = (Rejilla::nueva(120, 68), Rejilla::nueva(120, 68));
        for j in [0, 1, 30] {
            a.calcular(j, &mut ra);
        }
        b.calcular(30, &mut rb);
        assert_eq!(ra.celdas, rb.celdas);
        let vis = ra.celdas.iter().filter(|c| c.1 > 0).count();
        assert!(vis > 100 && vis < ra.celdas.len() / 2, "visibles: {vis}");
        // Sin saltos: entre ticks consecutivos cambia una fracción moderada.
        let mut prev = ra.celdas.clone();
        for j in 31..40 {
            a.calcular(j, &mut ra);
            let cambian = ra.celdas.iter().zip(&prev).filter(|(x, y)| x != y).count();
            assert!(cambian * 100 < vis * 70, "cambian {cambian} de {vis}");
            prev = ra.celdas.clone();
        }
        // La parte alta de la pantalla queda vacía.
        assert!(ra.celdas[..120 * 8].iter().all(|c| c.1 == 0));
    }

    #[test]
    fn fogata_determinista_visible_y_suave() {
        comprobar("");
    }

    #[test]
    fn franja_determinista_visible_y_suave() {
        comprobar("ancho = 1.0");
    }

    #[test]
    fn por_debajo_de_la_base_queda_vacio() {
        let mut g = gen_con("");
        let mut r = Rejilla::nueva(120, 68);
        for j in [0, 7, 40] {
            g.calcular(j, &mut r);
            // base = 0.78 → última fila dibujada: 52.
            assert!(r.celdas[53 * 120..].iter().all(|c| c.1 == 0));
            assert!(r.celdas[..53 * 120].iter().any(|c| c.1 >= 6));
        }
    }

    #[test]
    fn anima_segun_velocidad() {
        assert!(gen_con("").anima());
        assert!(!gen_con("velocidad = 0.0").anima());
    }
}
