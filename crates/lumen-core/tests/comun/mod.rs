#![allow(dead_code)]
use lumen_core::{Escena, Motor};
use std::path::Path;

/// Conduce el motor solo en los instantes que devuelve `proximo_tick`
/// (empezando en `ts[0]`, hasta pasar el último de `ts`) y, en cada instante
/// realmente ticado, comprueba que el marco incremental es idéntico píxel a
/// píxel al render completo.
pub fn verificar_incremental(escena_toml: &str, ancho: u32, alto: u32, fps_max: u32, ts: &[f64]) {
    let esc = Escena::desde_str(escena_toml).expect("escena válida");
    let dir = Path::new(".");
    let mut motor = Motor::new(&esc, dir, ancho, alto, 1.0, fps_max, 1);
    let fin = *ts.last().expect("ts no vacío");
    let mut t = ts[0];
    let mut ticks = 0;
    while t <= fin {
        let rects = motor.tick(t);
        ticks += 1;
        assert!(rects.len() <= lumen_core::motor::MAX_RECTS_TICK);
        let ref_ = Motor::render_completo(&esc, dir, ancho, alto, 1.0, 1, t);
        if motor.marco().data() != ref_.data() {
            let i = motor
                .marco()
                .data()
                .iter()
                .zip(ref_.data())
                .position(|(a, b)| a != b)
                .unwrap();
            let px = i / 4;
            panic!(
                "difieren en t={t}: píxel ({}, {})",
                px as u32 % ancho.max(1),
                px as u32 / ancho.max(1)
            );
        }
        match motor.proximo_tick(t) {
            Some(n) => {
                assert!(n > t, "proximo_tick no avanza: {n} <= {t}");
                t = n;
            }
            None => break,
        }
    }
    assert!(ticks > 0);
}

pub fn pasos(hasta: f64, paso: f64) -> Vec<f64> {
    let n = (hasta / paso).round() as usize;
    (0..=n).map(|k| k as f64 * paso).collect()
}
