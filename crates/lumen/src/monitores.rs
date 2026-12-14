//! Geometría de monitores sin Win32 (testeable en cualquier plataforma): orden de
//! los monitores, conversión de coordenadas de pantalla virtual a las del padre y
//! decisión de qué monitores tapa alguna ventana. Solo la usa Windows.
#![cfg_attr(not(windows), allow(dead_code))]

/// Rectángulo en coordenadas de pantalla virtual (el origen puede ser negativo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectV {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl RectV {
    /// Desde los bordes de un `RECT` (left, top, right, bottom).
    pub fn desde_bordes(l: i32, t: i32, r: i32, b: i32) -> Self {
        RectV {
            x: l,
            y: t,
            w: r.saturating_sub(l),
            h: b.saturating_sub(t),
        }
    }

    pub fn derecha(&self) -> i32 {
        self.x.saturating_add(self.w)
    }

    pub fn abajo(&self) -> i32 {
        self.y.saturating_add(self.h)
    }

    /// Ancho y alto en px, con mínimo 1.
    pub fn tamano(&self) -> (u32, u32) {
        (self.w.max(1) as u32, self.h.max(1) as u32)
    }

    /// Área de la intersección con `o` (0 si no se tocan).
    fn solape(&self, o: &RectV) -> i64 {
        let w = i64::from(self.derecha().min(o.derecha())) - i64::from(self.x.max(o.x));
        let h = i64::from(self.abajo().min(o.abajo())) - i64::from(self.y.max(o.y));
        if w > 0 && h > 0 {
            w * h
        } else {
            0
        }
    }

    /// ¿Cubre por completo a `o`?
    fn cubre(&self, o: &RectV) -> bool {
        self.x <= o.x && self.y <= o.y && self.derecha() >= o.derecha() && self.abajo() >= o.abajo()
    }
}

/// Orden estable de monitores: el principal primero (índice 0) y el resto por x, y.
pub fn ordenar(mut mons: Vec<(RectV, bool)>) -> Vec<RectV> {
    mons.sort_by_key(|(r, principal)| (!*principal, r.x, r.y));
    mons.into_iter().map(|(r, _)| r).collect()
}

/// Posición (x, y) de un monitor en coordenadas del cliente del padre. `cero` es
/// la imagen del punto (0,0) de pantalla en el padre (`MapWindowPoints(NULL, padre)`),
/// es decir, menos el origen del padre en pantalla; sirve con orígenes negativos.
pub fn a_coords_padre(r: &RectV, cero: (i32, i32)) -> (i32, i32) {
    (r.x.saturating_add(cero.0), r.y.saturating_add(cero.1))
}

/// Ventana de aplicación visible: su rectángulo y si está maximizada.
#[derive(Clone, Copy, Debug)]
pub struct VentanaV {
    pub rect: RectV,
    pub maximizada: bool,
}

/// Índice del monitor con más solape con `r` (el de menor índice en empate).
pub fn monitor_de(r: &RectV, mons: &[RectV]) -> Option<usize> {
    let mut mejor: Option<(usize, i64)> = None;
    for (i, m) in mons.iter().enumerate() {
        let a = r.solape(m);
        if a > 0 && mejor.is_none_or(|(_, b)| a > b) {
            mejor = Some((i, a));
        }
    }
    mejor.map(|(i, _)| i)
}

/// Por cada monitor: ¿lo tapa alguna ventana (la cubre entera o, con `maximizada`,
/// está maximizada en él)?
pub fn monitores_tapados(mons: &[RectV], ventanas: &[VentanaV], maximizada: bool) -> Vec<bool> {
    let mut res = vec![false; mons.len()];
    for v in ventanas {
        for (i, m) in mons.iter().enumerate() {
            if v.rect.cubre(m) {
                res[i] = true;
            }
        }
        if maximizada && v.maximizada {
            if let Some(i) = monitor_de(&v.rect, mons) {
                res[i] = true;
            }
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> RectV {
        RectV { x, y, w, h }
    }

    #[test]
    fn principal_primero_y_resto_por_posicion() {
        let v = ordenar(vec![
            (r(1920, 0, 1920, 1080), false),
            (r(0, 0, 1920, 1080), true),
            (r(-1280, 0, 1280, 1024), false),
            (r(-1280, -500, 800, 500), false),
        ]);
        assert_eq!(
            v,
            vec![
                r(0, 0, 1920, 1080),
                r(-1280, -500, 800, 500),
                r(-1280, 0, 1280, 1024),
                r(1920, 0, 1920, 1080)
            ]
        );
    }

    #[test]
    fn coords_padre_con_origenes_negativos() {
        // Padre con origen de pantalla (-1280, 0): (0,0) de pantalla cae en (1280, 0).
        assert_eq!(a_coords_padre(&r(-1280, 0, 1280, 1024), (1280, 0)), (0, 0));
        assert_eq!(a_coords_padre(&r(0, 0, 1920, 1080), (1280, 0)), (1280, 0));
        assert_eq!(
            a_coords_padre(&r(1920, -200, 10, 10), (1280, 0)),
            (3200, -200)
        );
        // Padre en el origen: identidad.
        assert_eq!(a_coords_padre(&r(-5, 7, 1, 1), (0, 0)), (-5, 7));
    }

    #[test]
    fn tapa_por_monitor() {
        let mons = [r(0, 0, 1920, 1080), r(1920, 0, 1920, 1080)];
        let ventanas = [VentanaV {
            rect: r(1920, 0, 1920, 1080),
            maximizada: false,
        }];
        assert_eq!(monitores_tapados(&mons, &ventanas, false), [false, true]);
        // Ventana parcial: no tapa.
        let parcial = [VentanaV {
            rect: r(100, 100, 800, 600),
            maximizada: false,
        }];
        assert_eq!(monitores_tapados(&mons, &parcial, true), [false, false]);
    }

    #[test]
    fn maximizada_solo_con_flag_y_en_su_monitor() {
        let mons = [r(0, 0, 1920, 1080), r(1920, 0, 1280, 1024)];
        // Maximizada en el 2.º con el borde invisible de Windows (-8) y barra de tareas.
        let v = [VentanaV {
            rect: r(1912, -8, 1296, 1008),
            maximizada: true,
        }];
        assert_eq!(monitores_tapados(&mons, &v, true), [false, true]);
        assert_eq!(monitores_tapados(&mons, &v, false), [false, false]);
    }

    #[test]
    fn ventana_que_cruza_dos_monitores_cubre_ambos() {
        let mons = [r(0, 0, 100, 100), r(100, 0, 100, 100)];
        let v = [VentanaV {
            rect: r(0, 0, 200, 100),
            maximizada: false,
        }];
        assert_eq!(monitores_tapados(&mons, &v, false), [true, true]);
    }

    #[test]
    fn monitor_de_sin_solape() {
        assert_eq!(monitor_de(&r(5000, 0, 10, 10), &[r(0, 0, 100, 100)]), None);
    }
}
