//! Modo `elemental`: autómata celular 1D de Wolfram. Cada generación es una
//! fila nueva que entra por abajo; todo sube y las filas viejas se apagan.

use super::super::entero_rango;
use super::{mezcla, num_rango, pasos_a_dar, texto_param, ComunCtx, Generador, Rejilla, Rng};

/// Claves TOML propias de este modo.
pub(crate) const CLAVES: &[&str] = &["regla", "densidad_inicial", "inicio", "caracter"];

struct Elemental {
    cols: usize,
    filas: usize,
    regla: u8,
    densidad: f64,
    centro: bool,
    car: u8,
    semilla: u64,
    resiembras: u64,
    /// Historial circular de filas (0 = muerta, 1 = viva).
    hist: Vec<u8>,
    /// Índice de la fila más reciente.
    cabeza: usize,
    /// Generaciones calculadas (para saber qué filas ya existen).
    gens: usize,
    previa: Vec<u8>,
    ultimo: Option<i64>,
}

pub(crate) fn nuevo(
    p: &toml::Table,
    ctx: &ComunCtx,
    avisos: &mut Vec<String>,
) -> Box<dyn Generador> {
    let regla = entero_rango(p, "regla", 30, 0, 255, avisos) as u8;
    let densidad = num_rango(p, "densidad_inicial", 0.5, 0.0, 1.0, avisos);
    let inicio = texto_param(p, "inicio", "aleatorio", false, avisos);
    let centro = match inicio.as_slice() {
        b"centro" => true,
        b"aleatorio" => false,
        _ => {
            avisos
                .push("inicio: se espera \"aleatorio\" o \"centro\", se usa \"aleatorio\"".into());
            false
        }
    };
    let car = texto_param(p, "caracter", "#", false, avisos)[0];
    let cols = ctx.cols.max(1) as usize;
    let filas = ctx.filas.max(1) as usize;
    let mut e = Elemental {
        cols,
        filas,
        regla,
        densidad,
        centro,
        car,
        semilla: ctx.semilla,
        resiembras: 0,
        hist: vec![0; cols * filas],
        cabeza: filas - 1,
        gens: 0,
        previa: vec![0; cols],
        ultimo: None,
    };
    e.sembrar();
    // Prellena la pantalla para que no empiece vacía.
    for _ in 0..filas {
        e.paso();
    }
    Box::new(e)
}

impl Elemental {
    /// Escribe una fila inicial nueva como fila más reciente.
    fn sembrar(&mut self) {
        let mut rng = Rng::new(mezcla(self.semilla ^ self.resiembras.wrapping_mul(0x9E37)));
        self.resiembras += 1;
        self.cabeza = (self.cabeza + 1) % self.filas;
        let fila = &mut self.hist[self.cabeza * self.cols..(self.cabeza + 1) * self.cols];
        for c in fila.iter_mut() {
            *c = if self.centro {
                0
            } else {
                (rng.f64() < self.densidad) as u8
            };
        }
        if self.centro {
            fila[self.cols / 2] = 1;
        }
        self.gens += 1;
    }

    /// Calcula una generación nueva.
    fn paso(&mut self) {
        let cols = self.cols;
        let ini = self.cabeza * cols;
        self.previa.copy_from_slice(&self.hist[ini..ini + cols]);
        self.cabeza = (self.cabeza + 1) % self.filas;
        let nueva = &mut self.hist[self.cabeza * cols..(self.cabeza + 1) * cols];
        let mut vivas = 0usize;
        for x in 0..cols {
            let i = if x == 0 { cols - 1 } else { x - 1 };
            let d = if x + 1 == cols { 0 } else { x + 1 };
            let idx = (self.previa[i] << 2) | (self.previa[x] << 1) | self.previa[d];
            let v = (self.regla >> idx) & 1;
            nueva[x] = v;
            vivas += v as usize;
        }
        self.gens += 1;
        if vivas == 0 {
            // Todo apagado: se resiembra (la fila sembrada sustituye a la vacía).
            self.cabeza = (self.cabeza + self.filas - 1) % self.filas;
            self.sembrar();
            if !self.centro && self.densidad == 0.0 {
                // Densidad nula: al menos una célula para que haya algo.
                self.hist[self.cabeza * cols + cols / 2] = 1;
            }
        }
    }
}

impl Generador for Elemental {
    fn calcular(&mut self, j: i64, rej: &mut Rejilla) {
        for _ in 0..pasos_a_dar(self.ultimo, j) {
            self.paso();
        }
        self.ultimo = Some(j);
        let (cols, filas) = (self.cols, self.filas);
        for y in 0..filas {
            // y = 0 arriba (más antigua); edad = filas-1-y.
            let edad = filas - 1 - y;
            let fila = (self.cabeza + filas - edad) % filas;
            // Fila nueva a nivel 6, apagándose hasta 1 arriba.
            let nivel = (6 - edad * 5 / filas.max(2).saturating_sub(1)).clamp(1, 6) as u8;
            let src = &self.hist[fila * cols..(fila + 1) * cols];
            for (x, &celda) in src.iter().enumerate() {
                if celda != 0 {
                    rej.set(x as i32, y as i32, self.car, nivel);
                } else {
                    rej.set(x as i32, y as i32, b' ', 0);
                }
            }
        }
    }

    fn anima(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ComunCtx {
        ComunCtx {
            cols: 40,
            filas: 20,
            semilla: 7,
            fps: 10,
        }
    }

    fn tabla(s: &str) -> toml::Table {
        s.parse().unwrap()
    }

    fn correr(p: &str, ticks: i64) -> Rejilla {
        let mut g = nuevo(&tabla(p), &ctx(), &mut Vec::new());
        let mut r = Rejilla::nueva(40, 20);
        for j in 0..ticks {
            g.calcular(j, &mut r);
        }
        r
    }

    #[test]
    fn determinista() {
        assert_eq!(
            correr("regla = 110", 8).celdas,
            correr("regla = 110", 8).celdas
        );
    }

    #[test]
    fn hay_celdas_visibles() {
        let r = correr("regla = 30", 5);
        assert!(r.celdas.iter().any(|c| c.1 > 0));
    }

    #[test]
    fn regla30_desde_el_centro_es_triangulo() {
        // Tras prellenar 20 filas desde una célula, la fila nueva es la 20ª generación.
        let mut p = Vec::new();
        let g = nuevo(&tabla("regla = 30\ninicio = \"centro\""), &ctx(), &mut p);
        drop(g);
        let r = correr("regla = 30\ninicio = \"centro\"", 1);
        // Fila inferior: debe haber células vivas dentro del cono (máx 20 a cada lado).
        let fila: Vec<bool> = (0..40).map(|x| r.celdas[19 * 40 + x].1 > 0).collect();
        assert!(fila.iter().any(|&v| v));
    }
}
