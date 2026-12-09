#![allow(dead_code)]
use lumen_core::{Escena, Motor};
use std::path::Path;

/// Comprueba que, tras cada tick en `ts`, el marco incremental es idéntico
/// píxel a píxel al render completo en ese instante.
pub fn verificar_incremental(escena_toml: &str, ancho: u32, alto: u32, ts: &[f64]) {
    let esc = Escena::desde_str(escena_toml).expect("escena válida");
    let dir = Path::new(".");
    let mut motor = Motor::new(&esc, dir, ancho, alto, 60, 1);
    for &t in ts {
        let rects = motor.tick(t);
        assert!(rects.len() <= 32);
        let ref_ = Motor::render_completo(&esc, dir, ancho, alto, 1, t);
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
    }
}

pub fn pasos(hasta: f64, paso: f64) -> Vec<f64> {
    let n = (hasta / paso).round() as usize;
    (0..=n).map(|k| k as f64 * paso).collect()
}
