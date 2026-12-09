//! Modo `laberinto`: se genera con backtracker recursivo paso a paso, se
//! resuelve (opcional), se queda un rato, se disuelve gradualmente (unos 6 s,
//! celdas apagándose en orden aleatorio) y empieza otro sobre negro.
//! Con estado: avanza `pasos_por_tick` pasos por tick (ver `pasos_a_dar`).

use super::{hash, num_rango, pasos_a_dar, ComunCtx, Generador, Rejilla, Rng, NIVELES};
use crate::capa::entero_rango;
use std::collections::VecDeque;

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["pasos_por_tick", "resolver", "pausa"];

/// Pasos que tarda en apagarse la estela del camino excavado.
const ESTELA: u64 = 40;

#[derive(PartialEq, Clone, Copy)]
enum Fase {
    Generando,
    Resolviendo,
    Pausa,
    Disolviendo,
}

struct Laberinto {
    semilla: u64,
    pasos_tick: u32,
    resolver: bool,
    /// Ticks de pausa al terminar.
    pausa: u32,
    // Geometría: celdas del laberinto y desplazamiento en la rejilla.
    mw: i32,
    mh: i32,
    ox: i32,
    oy: i32,
    ancho: i32,
    alto: i32,
    // Estado.
    ultimo: Option<i64>,
    ciclo: i64,
    fase: Fase,
    rng: Rng,
    /// Baldosas excavadas (true = pasillo) en la rejilla (2mw+1) x (2mh+1).
    libre: Vec<bool>,
    /// Último paso en que la cabeza pasó por la baldosa (0 = nunca).
    marca: Vec<u64>,
    pila: Vec<usize>,
    paso: u64,
    camino: Vec<usize>,
    revelado: usize,
    ticks_pausa: u32,
    /// Ticks de la disolución: umbrales (fase de inicio) y duración de cada fundido.
    dis_umbral: Vec<u16>,
    dis_inicio: u32,
    dis_fundido: u32,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let pasos_tick = entero_rango(p, "pasos_por_tick", 6, 1, 500, avisos) as u32;
    let resolver = match p.get("resolver") {
        None => true,
        Some(toml::Value::Boolean(b)) => *b,
        Some(_) => {
            avisos.push("resolver: se esperaba true/false, se usa true".into());
            true
        }
    };
    let pausa = num_rango(p, "pausa", 20.0, 0.0, 3600.0, avisos);
    let mw = ((ctx.cols - 1) / 2).max(1);
    let mh = ((ctx.filas - 1) / 2).max(1);
    let (ancho, alto) = (2 * mw + 1, 2 * mh + 1);
    let mut l = Laberinto {
        semilla: ctx.semilla,
        pasos_tick,
        resolver,
        pausa: (pausa * ctx.fps as f64).round() as u32,
        mw,
        mh,
        ox: (ctx.cols - ancho).max(0) / 2,
        oy: (ctx.filas - alto).max(0) / 2,
        ancho,
        alto,
        ultimo: None,
        ciclo: 0,
        fase: Fase::Generando,
        rng: Rng::new(0),
        libre: Vec::new(),
        marca: Vec::new(),
        pila: Vec::new(),
        paso: 0,
        camino: Vec::new(),
        revelado: 0,
        ticks_pausa: 0,
        dis_umbral: Vec::new(),
        dis_inicio: (4 * ctx.fps.max(1)).min(60_000),
        dis_fundido: (2 * ctx.fps.max(1)).max(1),
    };
    l.reiniciar();
    Box::new(l)
}

impl Laberinto {
    fn reiniciar(&mut self) {
        let n = (self.ancho * self.alto) as usize;
        self.rng = Rng::new(hash(self.semilla, self.ciclo, 0, 0x1ABE));
        self.libre = vec![false; n];
        self.marca = vec![0; n];
        self.camino.clear();
        self.revelado = 0;
        self.ticks_pausa = 0;
        self.fase = Fase::Generando;
        let i = self.rng.sig() as i32 % self.mw;
        let j = self.rng.sig() as i32 % self.mh;
        let b = self.baldosa(i.abs(), j.abs());
        self.libre[b] = true;
        self.pila = vec![b];
        self.paso = 1;
        self.marca[b] = 1;
    }

    /// Fija a cada baldosa un instante aleatorio en que empieza a apagarse.
    fn empezar_disolucion(&mut self) {
        let n = self.libre.len();
        let mut rng = Rng::new(hash(self.semilla, self.ciclo, 0, 0xD150));
        self.dis_umbral.clear();
        let d = self.dis_inicio.max(1) as u64;
        for _ in 0..n {
            self.dis_umbral.push((rng.sig() % d) as u16);
        }
        self.ticks_pausa = 0;
        self.fase = Fase::Disolviendo;
    }

    fn baldosa(&self, i: i32, j: i32) -> usize {
        ((2 * j + 1) * self.ancho + 2 * i + 1) as usize
    }

    /// Un paso del backtracker: excava hacia un vecino o retrocede.
    fn paso_generar(&mut self) {
        self.paso += 1;
        let Some(&cima) = self.pila.last() else {
            self.fase = if self.resolver {
                self.camino = self.resolver_bfs();
                Fase::Resolviendo
            } else {
                Fase::Pausa
            };
            return;
        };
        let a = self.ancho as usize;
        let (x, y) = (cima % a, cima / a);
        let mut vec = [(0usize, 0usize); 4];
        let mut n = 0;
        for (dx, dy) in [(2i32, 0i32), (-2, 0), (0, 2), (0, -2)] {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if nx < 1 || ny < 1 || nx >= self.ancho - 1 || ny >= self.alto - 1 {
                continue;
            }
            if !self.libre[ny as usize * a + nx as usize] {
                vec[n] = (nx as usize, ny as usize);
                n += 1;
            }
        }
        if n == 0 {
            self.pila.pop();
            if let Some(&c) = self.pila.last() {
                self.marca[c] = self.paso;
            }
            return;
        }
        let (nx, ny) = vec[self.rng.sig() as usize % n];
        let pared = ((y + ny) / 2) * a + (x + nx) / 2;
        let dest = ny * a + nx;
        self.libre[pared] = true;
        self.libre[dest] = true;
        self.marca[pared] = self.paso;
        self.marca[dest] = self.paso;
        self.pila.push(dest);
    }

    /// BFS de la esquina superior izquierda a la inferior derecha.
    fn resolver_bfs(&self) -> Vec<usize> {
        let a = self.ancho as usize;
        let ini = self.baldosa(0, 0);
        let fin = self.baldosa(self.mw - 1, self.mh - 1);
        let mut prev = vec![usize::MAX; self.libre.len()];
        let mut cola = VecDeque::from([ini]);
        prev[ini] = ini;
        while let Some(c) = cola.pop_front() {
            if c == fin {
                break;
            }
            let (x, y) = (c % a, c / a);
            for (nx, ny) in [
                (x + 1, y),
                (x.wrapping_sub(1), y),
                (x, y + 1),
                (x, y.wrapping_sub(1)),
            ] {
                if nx >= a || ny >= self.alto as usize {
                    continue;
                }
                let v = ny * a + nx;
                if self.libre[v] && prev[v] == usize::MAX {
                    prev[v] = c;
                    cola.push_back(v);
                }
            }
        }
        let mut cam = Vec::new();
        if prev[fin] != usize::MAX {
            let mut c = fin;
            while c != ini {
                cam.push(c);
                c = prev[c];
            }
            cam.push(ini);
            cam.reverse();
        }
        cam
    }
}

impl Generador for Laberinto {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        let pasos = pasos_a_dar(self.ultimo, j);
        self.ultimo = Some(j);
        for _ in 0..pasos {
            match self.fase {
                Fase::Generando => {
                    for _ in 0..self.pasos_tick {
                        if self.fase != Fase::Generando {
                            break;
                        }
                        self.paso_generar();
                    }
                }
                Fase::Resolviendo => {
                    self.paso += self.pasos_tick as u64;
                    self.revelado =
                        (self.revelado + 2 * self.pasos_tick as usize).min(self.camino.len());
                    if self.revelado >= self.camino.len() {
                        self.fase = Fase::Pausa;
                    }
                }
                Fase::Pausa => {
                    self.paso += self.pasos_tick as u64;
                    self.ticks_pausa += 1;
                    if self.ticks_pausa >= self.pausa {
                        self.empezar_disolucion();
                    }
                }
                Fase::Disolviendo => {
                    self.paso += self.pasos_tick as u64;
                    self.ticks_pausa += 1;
                    if self.ticks_pausa >= self.dis_inicio + self.dis_fundido {
                        self.ciclo += 1;
                        self.reiniciar();
                    }
                }
            }
        }
        self.dibujar(rej);
    }

    fn anima(&self) -> bool {
        true
    }
}

impl Laberinto {
    fn dibujar(&self, rej: &mut Rejilla) {
        rej.limpiar();
        let (w, h) = (self.ancho, self.alto);
        let libre =
            |x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && self.libre[(y * w + x) as usize];
        // Pared visible: baldosa no excavada con algún pasillo en sus 8 vecinas.
        let visible = |x: i32, y: i32| -> bool {
            x >= 0
                && y >= 0
                && x < w
                && y < h
                && !libre(x, y)
                && (-1..=1).any(|dy| (-1..=1).any(|dx| libre(x + dx, y + dy)))
        };
        for y in 0..h {
            for x in 0..w {
                let (cx, cy) = (self.ox + x, self.oy + y);
                if visible(x, y) {
                    let hor = visible(x - 1, y) || visible(x + 1, y);
                    let ver = visible(x, y - 1) || visible(x, y + 1);
                    let ch = match (hor, ver) {
                        (true, true) => b'+',
                        (true, false) => b'-',
                        (false, true) => b'|',
                        _ => b'+',
                    };
                    rej.set(cx, cy, ch, 3);
                } else if libre(x, y) {
                    // Estela del camino recién excavado.
                    let m = self.marca[(y * w + x) as usize];
                    let edad = self.paso.saturating_sub(m);
                    if m > 0 && edad < ESTELA {
                        let nivel = 1 + ((ESTELA - edad) * (NIVELES as u64 - 2) / ESTELA) as u8;
                        let ch = match edad {
                            0..=6 => b'o',
                            7..=18 => b':',
                            _ => b'.',
                        };
                        rej.set(cx, cy, ch, nivel);
                    }
                }
            }
        }
        // Cabeza del generador.
        if self.fase == Fase::Generando {
            if let Some(&c) = self.pila.last() {
                let (x, y) = ((c as i32) % w, (c as i32) / w);
                rej.set(self.ox + x, self.oy + y, b'@', NIVELES);
            }
        }
        // Camino de la solución.
        if self.fase != Fase::Generando {
            let n = self.revelado;
            for (k, &c) in self.camino.iter().take(n).enumerate() {
                let (x, y) = ((c as i32) % w, (c as i32) / w);
                let cola = n - k;
                let (ch, nivel) = if k + 1 == n && self.fase == Fase::Resolviendo {
                    (b'@', NIVELES)
                } else if cola < 24 {
                    (b'*', 7)
                } else {
                    (b'*', 5)
                };
                rej.set(self.ox + x, self.oy + y, ch, nivel);
            }
        }
        if self.fase == Fase::Disolviendo {
            self.disolver(rej);
        }
    }

    /// Baja el nivel de cada baldosa según su instante de apagado.
    fn disolver(&self, rej: &mut Rejilla) {
        let (w, h) = (self.ancho, self.alto);
        let f = self.dis_fundido;
        for y in 0..h {
            for x in 0..w {
                let (cx, cy) = (self.ox + x, self.oy + y);
                if cx < 0 || cy < 0 || cx >= rej.cols || cy >= rej.filas {
                    continue;
                }
                let i = (cy * rej.cols + cx) as usize;
                let (ch, nivel) = rej.celdas[i];
                if nivel == 0 {
                    continue;
                }
                let ini = self.dis_umbral[(y * w + x) as usize] as u32;
                let t = self.ticks_pausa.saturating_sub(ini);
                let nuevo = (nivel as u32 * f.saturating_sub(t) / f) as u8;
                rej.set(cx, cy, ch, nuevo);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(extra: &str) -> Box<dyn Generador> {
        let ctx = ComunCtx {
            cols: 41,
            filas: 23,
            semilla: 9,
            fps: 10,
        };
        nuevo(&extra.parse().unwrap(), &ctx, &mut Vec::new())
    }

    #[test]
    fn determinista_y_visible() {
        let (mut a, mut b) = (gen(""), gen(""));
        let (mut ra, mut rb) = (Rejilla::nueva(41, 23), Rejilla::nueva(41, 23));
        for j in 0..60 {
            a.calcular(j, &mut ra);
            b.calcular(j, &mut rb);
        }
        assert_eq!(ra.celdas, rb.celdas);
        assert!(ra.celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn genera_resuelve_y_disuelve() {
        let mut g = gen("pausa = 1.0\npasos_por_tick = 50");
        let mut r = Rejilla::nueva(41, 23);
        let mut vio_camino = false;
        let mut llenos = 0;
        let mut disuelto = false;
        for j in 0..600 {
            g.calcular(j, &mut r);
            vio_camino |= r.celdas.iter().any(|c| c.0 == b'*');
            let vis = r.celdas.iter().filter(|c| c.1 > 0).count();
            if vis > 300 {
                llenos += 1;
            }
            if llenos > 0 && vis < 50 {
                disuelto = true;
            }
        }
        assert!(vio_camino, "no se mostró la solución");
        assert!(disuelto, "no se disolvió");
    }

    #[test]
    fn sin_saltos_bruscos() {
        let ctx = ComunCtx {
            cols: 120,
            filas: 68,
            semilla: 5,
            fps: 10,
        };
        let p: toml::Table = "pausa = 3.0".parse().unwrap();
        let mut g = nuevo(&p, &ctx, &mut Vec::new());
        let mut r = Rejilla::nueva(120, 68);
        let mut ant: Vec<_> = Vec::new();
        let mut vacio = 0;
        for j in 0..5000 {
            g.calcular(j, &mut r);
            if j > 0 {
                let dif = r.celdas.iter().zip(&ant).filter(|(a, b)| a != b).count();
                assert!(dif * 4 <= r.celdas.len(), "salto en tick {j}: {dif}");
            }
            if r.celdas.iter().all(|c| c.1 == 0) {
                vacio += 1;
                assert!(vacio < 50, "pantalla vacía");
            } else {
                vacio = 0;
            }
            ant.clone_from(&r.celdas);
        }
    }
}
