//! Texto bitmap: atlas de glifos ASCII (fuente 8×8 de dominio público,
//! `font8x8`) rasterizados una vez como máscaras con escala entera, sin
//! antialias.

use crate::geom::Rect;
use font8x8::legacy::BASIC_LEGACY;

const PRIMERO: u8 = 0x20;
const ULTIMO: u8 = 0x7E;

/// Máscaras de los glifos 0x20..=0x7E, de `8*escala` px de lado (1 = encendido).
pub struct Atlas {
    lado: usize,
    mascaras: Vec<Vec<u8>>,
}

impl Atlas {
    pub fn nuevo(escala: u32) -> Atlas {
        let escala = escala.max(1) as usize;
        let lado = 8 * escala;
        let mascaras = (PRIMERO..=ULTIMO)
            .map(|c| {
                let filas = BASIC_LEGACY[c as usize];
                let mut m = vec![0u8; lado * lado];
                for (fy, byte) in filas.iter().enumerate() {
                    for fx in 0..8 {
                        // El bit 0 es el píxel de más a la izquierda.
                        if byte & (1 << fx) == 0 {
                            continue;
                        }
                        for dy in 0..escala {
                            let o = (fy * escala + dy) * lado + fx * escala;
                            m[o..o + escala].fill(1);
                        }
                    }
                }
                m
            })
            .collect();
        Atlas { lado, mascaras }
    }

    /// Lado del glifo en px.
    pub fn lado(&self) -> u32 {
        self.lado as u32
    }

    /// Máscara del carácter (`lado × lado`, 1 = encendido); `None` si no es
    /// ASCII imprimible.
    pub fn mascara(&self, ch: u8) -> Option<&[u8]> {
        (PRIMERO..=ULTIMO)
            .contains(&ch)
            .then(|| self.mascaras[(ch - PRIMERO) as usize].as_slice())
    }

    /// Compone el glifo `ch` con su esquina superior izquierda en (`x`, `y`)
    /// (coordenadas de pantalla). `lienzo` corresponde al rect `recorte`; lo
    /// que cae fuera se descarta. `rgba` es sin premultiplicar.
    pub fn pintar_glifo(
        &self,
        lienzo: &mut tiny_skia::Pixmap,
        recorte: &Rect,
        x: i32,
        y: i32,
        ch: u8,
        rgba: [u8; 4],
    ) {
        let Some(mascara) = self.mascara(ch) else {
            return;
        };
        let a = rgba[3] as u32;
        if a == 0 {
            return;
        }
        let caja = Rect {
            x,
            y,
            w: self.lado as u32,
            h: self.lado as u32,
        };
        let lim = Rect {
            x: recorte.x,
            y: recorte.y,
            w: recorte.w.min(lienzo.width()),
            h: recorte.h.min(lienzo.height()),
        };
        let Some(vis) = caja.interseca(&lim) else {
            return;
        };
        let pm = |c: u8| ((c as u32 * a + 127) / 255) as u8;
        let src = [pm(rgba[0]), pm(rgba[1]), pm(rgba[2]), a as u8];
        let inv = 255 - a;
        let ancho = lienzo.width() as usize;
        let datos = lienzo.data_mut();
        for py in vis.y..vis.y + vis.h as i32 {
            let n = vis.w as usize;
            let m = (py - y) as usize * self.lado + (vis.x - x) as usize;
            let o = ((py - recorte.y) as usize * ancho + (vis.x - recorte.x) as usize) * 4;
            let pixeles = datos[o..o + n * 4].as_chunks_mut::<4>().0;
            for (px, &encendido) in pixeles.iter_mut().zip(&mascara[m..m + n]) {
                if encendido == 0 {
                    continue;
                }
                for (d, s) in px.iter_mut().zip(src) {
                    *d = s.saturating_add(((*d as u32 * inv + 127) / 255) as u8);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lienzo(w: u32, h: u32) -> tiny_skia::Pixmap {
        let mut p = tiny_skia::Pixmap::new(w, h).unwrap();
        p.fill(tiny_skia::Color::BLACK);
        p
    }

    fn encendidos(p: &tiny_skia::Pixmap) -> usize {
        p.data().chunks(4).filter(|c| c[0] != 0).count()
    }

    #[test]
    fn a_tiene_pixeles_y_espacio_no() {
        let at = Atlas::nuevo(1);
        assert!(at.mascara(b'A').unwrap().contains(&1));
        assert!(at.mascara(b' ').unwrap().iter().all(|&b| b == 0));
        assert!(at.mascara(b'\n').is_none());
        assert!(at.mascara(0x7F).is_none());
    }

    #[test]
    fn escala_multiplica_los_pixeles() {
        let n1 = at_pixeles(1);
        assert_eq!(at_pixeles(3), n1 * 9);
        assert_eq!(Atlas::nuevo(3).lado(), 24);
    }

    fn at_pixeles(e: u32) -> usize {
        Atlas::nuevo(e)
            .mascara(b'A')
            .unwrap()
            .iter()
            .filter(|&&b| b == 1)
            .count()
    }

    #[test]
    fn pinta_completo_y_espacio_vacio() {
        let at = Atlas::nuevo(2);
        let rec = Rect {
            x: 0,
            y: 0,
            w: 32,
            h: 32,
        };
        let mut l = lienzo(32, 32);
        at.pintar_glifo(&mut l, &rec, 4, 4, b' ', [255, 255, 255, 255]);
        assert_eq!(encendidos(&l), 0);
        at.pintar_glifo(&mut l, &rec, 4, 4, b'A', [255, 255, 255, 255]);
        assert_eq!(encendidos(&l), at_pixeles(2));
    }

    #[test]
    fn recorte_parcial_coincide_con_el_completo() {
        let at = Atlas::nuevo(2);
        let (gx, gy) = (10, 6);
        let todo = Rect {
            x: 0,
            y: 0,
            w: 48,
            h: 40,
        };
        let mut completo = lienzo(48, 40);
        at.pintar_glifo(&mut completo, &todo, gx, gy, b'@', [200, 100, 50, 128]);
        // Recorte que corta el glifo por la mitad y no empieza en el origen.
        let rec = Rect {
            x: 14,
            y: 9,
            w: 7,
            h: 5,
        };
        let mut parcial = lienzo(rec.w, rec.h);
        at.pintar_glifo(&mut parcial, &rec, gx, gy, b'@', [200, 100, 50, 128]);
        for fy in 0..rec.h {
            for fx in 0..rec.w {
                let a = ((fy * rec.w + fx) * 4) as usize;
                let b = (((rec.y as u32 + fy) * 48 + rec.x as u32 + fx) * 4) as usize;
                assert_eq!(parcial.data()[a..a + 4], completo.data()[b..b + 4]);
            }
        }
        // Glifo totalmente fuera o con coordenadas negativas: sin pánico.
        at.pintar_glifo(&mut parcial, &rec, -100, -100, b'@', [255; 4]);
        at.pintar_glifo(&mut parcial, &rec, 100, 100, b'@', [255; 4]);
        at.pintar_glifo(&mut parcial, &rec, 12, 7, b'@', [255; 4]);
    }
}
