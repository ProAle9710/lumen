mod comun;
use comun::{pasos, verificar_incremental};
use lumen_core::{Escena, Motor};
use std::path::Path;
use std::time::Instant;

const DOS: &str = r##"
fondo = { de = "#000", a = "#102040", angulo = 90 }
[[capa]]
tipo = "parpadeo"
x = 0.2
y = 0.3
lado = 20
periodo = 1.0
color = "#ff0000"
[[capa]]
tipo = "parpadeo"
x = 0.22
y = 0.32
lado = 17
periodo = 0.7
color = "#00ff0080"
"##;

fn esc(s: &str) -> Escena {
    Escena::desde_str(s).unwrap()
}

#[test]
fn incremental_igual_a_completo() {
    verificar_incremental(DOS, 640, 360, 60, &pasos(5.0, 0.1));
    verificar_incremental(DOS, 640, 360, 4, &pasos(5.0, 0.1));
}

#[test]
fn escena_quieta_duerme() {
    let mut m = Motor::new(
        &esc("fondo = \"#123456\"\n"),
        Path::new("."),
        64,
        36,
        1.0,
        10,
        1,
    );
    assert_eq!(m.proximo_tick(0.0), None);
    assert!(m.tick(0.0).is_empty());
}

#[test]
fn respeta_fps_max() {
    let e = esc("[[capa]]\ntipo = \"parpadeo\"\nperiodo = 0.01\n");
    let mut m = Motor::new(&e, Path::new("."), 64, 36, 1.0, 10, 1);
    for k in 0..20 {
        let t = k as f64 * 0.1;
        m.tick(t);
        let p = m.proximo_tick(t).unwrap();
        assert!(p - t >= 0.1 - 1e-9, "t={t} p={p}");
    }
}

#[test]
fn salto_de_tiempo_un_solo_tick() {
    let e = esc(DOS);
    let mut m = Motor::new(&e, Path::new("."), 640, 360, 1.0, 10, 1);
    m.tick(0.0);
    let ini = Instant::now();
    m.tick(36000.0);
    assert!(ini.elapsed().as_millis() < 50);
    let r = Motor::render_completo(&e, Path::new("."), 640, 360, 1.0, 1, 36000.0);
    assert_eq!(m.marco().data(), r.data());
}

#[test]
fn redimensionar_igual_a_nuevo() {
    let e = esc(DOS);
    let mut a = Motor::new(&e, Path::new("."), 1920, 1080, 1.0, 10, 1);
    a.tick(0.0);
    a.redimensionar(1280, 720);
    let mut b = Motor::new(&e, Path::new("."), 1280, 720, 1.0, 10, 1);
    for t in [0.0, 0.3, 1.2] {
        a.tick(t);
        b.tick(t);
        assert_eq!(a.marco().data(), b.marco().data(), "t={t}");
    }
}

#[test]
fn capa_desconocida_se_omite() {
    let e = esc("[[capa]]\ntipo = \"lluvia\"\n");
    let mut m = Motor::new(&e, Path::new("."), 64, 36, 1.0, 10, 1);
    assert!(m.avisos().iter().any(|a| a.contains("lluvia")));
    assert!(m.tick(0.0).is_empty());
}

#[test]
fn tamano_cero_no_entra_en_panico() {
    let mut m = Motor::new(&esc(DOS), Path::new("."), 0, 0, 1.0, 10, 1);
    m.tick(0.0);
    assert_eq!((m.marco().width(), m.marco().height()), (1, 1));
}

#[test]
fn redimensionar_y_forzar_devuelven_pantalla_completa() {
    let mut m = Motor::new(&esc(DOS), Path::new("."), 640, 360, 1.0, 10, 1);
    m.tick(0.0);
    m.redimensionar(320, 200);
    assert_eq!(m.tick(0.0), vec![m.rect_total()]);
    assert_eq!(m.rect_total().w, 320);
    m.forzar_completo();
    let t = 0.4;
    assert_eq!(m.tick(t), vec![m.rect_total()]);
    let r = Motor::render_completo(&esc(DOS), Path::new("."), 320, 200, 1.0, 1, t);
    assert_eq!(m.marco().data(), r.data());
}

#[test]
fn escala_media_equivale_a_960x540() {
    let e =
        esc("[[capa]]\ntipo = \"parpadeo\"\nx = 0.25\ny = 0.25\nlado = 20\ncolor = \"#ff0000\"\n");
    let p = Motor::render_completo(&e, Path::new("."), 960, 540, 0.5, 1, 0.0);
    let rojo = |x: u32, y: u32| p.data()[((y * 960 + x) * 4) as usize..][..4] == [255, 0, 0, 255];
    let (x0, y0) = (240, 135);
    let n = (0..540)
        .flat_map(|y| (0..960).map(move |x| (x, y)))
        .filter(|&(x, y)| rojo(x, y))
        .count();
    assert_eq!(n, 100, "lado esperado 10 px");
    assert!(rojo(x0, y0) && rojo(x0 + 9, y0 + 9) && !rojo(x0 + 10, y0));
}

#[test]
fn pantalla_completa_no_crece_el_scratch() {
    let mut m = Motor::new(&esc(DOS), Path::new("."), 640, 360, 1.0, 10, 1);
    m.tick(0.0);
    m.forzar_completo();
    assert_eq!(m.tick(0.4), vec![m.rect_total()]);
    assert!(m.capacidad_scratch() < 640 * 360 * 4);
    m.redimensionar(320, 200);
    m.tick(0.0);
    assert!(m.capacidad_scratch() < 320 * 200 * 4);
}

#[test]
fn param_desconocido_avisa() {
    let e = esc("[[capa]]\ntipo = \"parpadeo\"\nlado = nan\nzzz = 1\n");
    let m = Motor::new(&e, Path::new("."), 64, 36, 1.0, 10, 1);
    assert_eq!(m.avisos().len(), 2, "{:?}", m.avisos());
}
