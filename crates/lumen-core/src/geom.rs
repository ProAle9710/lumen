#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    fn x2(&self) -> i64 {
        self.x as i64 + self.w as i64
    }
    fn y2(&self) -> i64 {
        self.y as i64 + self.h as i64
    }

    /// Caja mínima que contiene a ambos. Los rects de tamaño cero también cuentan.
    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        let x2 = self.x2().max(o.x2());
        let y2 = self.y2().max(o.y2());
        Rect {
            x,
            y,
            w: (x2 - x as i64).min(u32::MAX as i64) as u32,
            h: (y2 - y as i64).min(u32::MAX as i64) as u32,
        }
    }

    pub fn interseca(&self, o: &Rect) -> Option<Rect> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let x2 = self.x2().min(o.x2());
        let y2 = self.y2().min(o.y2());
        if x2 <= x as i64 || y2 <= y as i64 {
            return None;
        }
        Some(Rect {
            x,
            y,
            w: (x2 - x as i64).min(u32::MAX as i64) as u32,
            h: (y2 - y as i64).min(u32::MAX as i64) as u32,
        })
    }

    pub fn recortar(&self, ancho: u32, alto: u32) -> Option<Rect> {
        self.interseca(&Rect {
            x: 0,
            y: 0,
            w: ancho,
            h: alto,
        })
    }

    pub fn area(&self) -> u64 {
        self.w as u64 * self.h as u64
    }

    /// Solapados o adyacentes por un tramo de borde (el contacto solo por una
    /// esquina no cuenta).
    fn toca(&self, o: &Rect) -> bool {
        if self.w == 0 || self.h == 0 || o.w == 0 || o.h == 0 {
            return false;
        }
        let ox = (self.x as i64) < o.x2() && (o.x as i64) < self.x2();
        let oy = (self.y as i64) < o.y2() && (o.y as i64) < self.y2();
        let tx = (self.x as i64) <= o.x2() && (o.x as i64) <= self.x2();
        let ty = (self.y as i64) <= o.y2() && (o.y as i64) <= self.y2();
        (ox && ty) || (oy && tx)
    }
}

fn unir_tocados(rects: Vec<Rect>) -> Vec<Rect> {
    let mut v: Vec<Rect> = rects.into_iter().filter(|r| r.w > 0 && r.h > 0).collect();
    loop {
        let mut cambio = false;
        let mut i = 0;
        while i < v.len() {
            let mut j = i + 1;
            while j < v.len() {
                if v[i].toca(&v[j]) {
                    v[i] = v[i].union(&v[j]);
                    v.swap_remove(j);
                    cambio = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        if !cambio {
            return v;
        }
    }
}

/// Une rects solapados o adyacentes; si quedan más de `max`, agrupa por celdas
/// de una rejilla hasta ≤ `max`. El resultado cubre todo píxel de la entrada.
pub fn fusionar(rects: Vec<Rect>, max: usize) -> Vec<Rect> {
    let max = max.max(1);
    // Con muchos rects, la pasada O(n²) sale cara: ir directo a la rejilla.
    let mut v = if rects.len() > 256 {
        rects.into_iter().filter(|r| r.w > 0 && r.h > 0).collect()
    } else {
        unir_tocados(rects)
    };
    if v.len() <= max {
        return v;
    }
    let caja = v.iter().skip(1).fold(v[0], |a, r| a.union(r));
    let mut n = (max as f64).sqrt().floor() as u64;
    n = n.max(1);
    loop {
        let celda_w = (caja.w as u64).div_ceil(n).max(1);
        let celda_h = (caja.h as u64).div_ceil(n).max(1);
        let mut celdas: Vec<Option<Rect>> = vec![None; (n * n) as usize];
        for r in &v {
            let cx = (r.x as i64 - caja.x as i64) as u64 + r.w as u64 / 2;
            let cy = (r.y as i64 - caja.y as i64) as u64 + r.h as u64 / 2;
            let ix = (cx / celda_w).min(n - 1);
            let iy = (cy / celda_h).min(n - 1);
            let c = &mut celdas[(iy * n + ix) as usize];
            *c = Some(match c {
                Some(a) => a.union(r),
                None => *r,
            });
        }
        let agrupados = unir_tocados(celdas.into_iter().flatten().collect());
        if agrupados.len() <= max || n == 1 {
            v = agrupados;
            break;
        }
        n -= 1;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Xorshift(u64);
    impl Xorshift {
        fn sig(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
    }

    #[test]
    fn fusionar_cubre_entrada() {
        let mut rng = Xorshift(0x9E3779B97F4A7C15);
        let rects: Vec<Rect> = (0..200)
            .map(|_| Rect {
                x: (rng.sig() % 1900) as i32,
                y: (rng.sig() % 1060) as i32,
                w: (rng.sig() % 20 + 1) as u32,
                h: (rng.sig() % 20 + 1) as u32,
            })
            .collect();
        let salida = fusionar(rects.clone(), 16);
        assert!(salida.len() <= 16, "len = {}", salida.len());
        for r in &rects {
            for py in r.y..r.y + r.h as i32 {
                for px in r.x..r.x + r.w as i32 {
                    assert!(
                        salida.iter().any(|s| px >= s.x
                            && py >= s.y
                            && (px as i64) < s.x as i64 + s.w as i64
                            && (py as i64) < s.y as i64 + s.h as i64),
                        "píxel ({px},{py}) sin cubrir"
                    );
                }
            }
        }
    }

    #[test]
    fn fusionar_no_infla_sin_necesidad() {
        let a = Rect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
        };
        let b = Rect {
            x: 1000,
            y: 800,
            w: 5,
            h: 5,
        };
        let mut s = fusionar(vec![a, b], 16);
        s.sort_by_key(|r| r.x);
        assert_eq!(s, vec![a, b]);
    }

    fn cubre(salida: &[Rect], r: &Rect) -> bool {
        (r.y..r.y + r.h as i32).all(|py| {
            (r.x..r.x + r.w as i32).all(|px| {
                salida.iter().any(|s| {
                    px >= s.x
                        && py >= s.y
                        && (px as i64) < s.x as i64 + s.w as i64
                        && (py as i64) < s.y as i64 + s.h as i64
                })
            })
        })
    }

    #[test]
    fn fusionar_muchos_rects() {
        let mut rng = Xorshift(12345);
        let rects: Vec<Rect> = (0..5000)
            .map(|_| Rect {
                x: (rng.sig() % 1900) as i32,
                y: (rng.sig() % 1060) as i32,
                w: (rng.sig() % 8 + 1) as u32,
                h: (rng.sig() % 8 + 1) as u32,
            })
            .collect();
        let salida = fusionar(rects.clone(), 32);
        assert!(salida.len() <= 32, "len = {}", salida.len());
        assert!(rects.iter().all(|r| cubre(&salida, r)));
    }

    #[test]
    fn esquina_sola_no_fusiona() {
        let a = Rect {
            x: 0,
            y: 0,
            w: 10,
            h: 10,
        };
        let b = Rect {
            x: 10,
            y: 10,
            w: 5,
            h: 5,
        };
        assert_eq!(fusionar(vec![a, b], 16).len(), 2);
        let c = Rect {
            x: 10,
            y: 3,
            w: 5,
            h: 5,
        };
        assert_eq!(fusionar(vec![a, c], 16).len(), 1);
    }

    #[test]
    fn union_no_desborda() {
        let a = Rect {
            x: i32::MIN,
            y: 0,
            w: 1,
            h: 1,
        };
        let b = Rect {
            x: i32::MAX,
            y: 0,
            w: u32::MAX,
            h: 1,
        };
        assert_eq!(a.union(&b).w, u32::MAX);
    }

    #[test]
    fn interseca_y_recortar() {
        let a = Rect {
            x: -5,
            y: -5,
            w: 10,
            h: 10,
        };
        assert_eq!(
            a.recortar(100, 100),
            Some(Rect {
                x: 0,
                y: 0,
                w: 5,
                h: 5
            })
        );
        assert_eq!(
            a.interseca(&Rect {
                x: 5,
                y: 0,
                w: 3,
                h: 3
            }),
            None
        );
        assert_eq!(a.area(), 100);
    }
}
