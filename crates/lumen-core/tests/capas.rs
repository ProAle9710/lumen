mod comun;
use comun::{pasos, verificar_incremental};
use lumen_core::{Escena, Motor};
use std::path::Path;

const ESTRELLAS: &str = r##"
fondo = "#000000"
[[capa]]
tipo = "estrellas"
cantidad = 300
tamano = [0.6, 2.4]
titilan = 0.3
fps = 4
reordenar_cada = 5
semilla = 7
"##;

const ONDA: &str = r##"
fondo = { de = "#000", a = "#050510", angulo = 90 }
[[capa]]
tipo = "onda"
y = 0.7
amplitud = 0.05
velocidad = 0.2
fps = 10
"##;

const POLVO: &str = r##"
fondo = "#000000"
[[capa]]
tipo = "polvo"
cantidad = 150
tamano = [0.5, 3.0]
deriva = [0.01, 0.05]
direccion = 200
fps = 6
"##;

const ASCII_CAMPO: &str = r##"
fondo = "#000000"
[[capa]]
tipo = "ascii"
modo = "campo"
escala = 1
velocidad = 0.05
fps = 10
"##;

const ASCII_LLUVIA: &str = r##"
fondo = "#000000"
[[capa]]
tipo = "ascii"
modo = "lluvia"
escala = 1
densidad = 0.4
fps = 10
"##;

const SVG: &str = r##"
fondo = "#101020"
[[capa]]
tipo = "svg"
archivo = "tests/data/luna.svg"
x = 0.8
y = 0.15
ancho = 0.1
"##;

fn capa(escena: &str) -> String {
    // Cuerpo de las capas de una escena (sin la línea de fondo).
    escena.lines().skip(2).collect::<Vec<_>>().join("\n")
}

fn juntas() -> String {
    format!(
        "fondo = \"#000000\"\n{}\n{}\n{}\n{}\n",
        capa(SVG),
        capa(ESTRELLAS),
        capa(ONDA),
        capa(POLVO)
    )
}

fn incremental(escena: &str) {
    verificar_incremental(escena, 640, 360, 10, &pasos(20.0, 0.1));
    verificar_incremental(escena, 640, 360, 4, &pasos(20.0, 0.25));
}

#[test]
fn estrellas_incremental() {
    incremental(ESTRELLAS);
}

#[test]
fn onda_incremental() {
    incremental(ONDA);
}

#[test]
fn polvo_incremental() {
    incremental(POLVO);
}

#[test]
fn ascii_campo_incremental() {
    incremental(ASCII_CAMPO);
}

#[test]
fn ascii_lluvia_incremental() {
    incremental(ASCII_LLUVIA);
}

/// Medición de coste a 1920×1080 (cargo test --release -- --ignored --nocapture).
#[test]
#[ignore]
fn ascii_coste() {
    for (nombre, toml) in [("campo", ASCII_CAMPO), ("lluvia", ASCII_LLUVIA)] {
        let toml = toml.replace("escala = 1", "escala = 2");
        let e = esc(&toml);
        let (w, h) = (1920u32, 1080u32);
        let mut m = Motor::new(&e, Path::new("."), w, h, 1.0, 10, 1);
        m.tick(0.0);
        let (mut t, n) = (0.0, 200);
        let (mut pix, ini) = (0u64, std::time::Instant::now());
        for _ in 0..n {
            t += 0.1;
            pix += m.tick(t).iter().map(|r| r.area()).sum::<u64>();
        }
        println!(
            "ascii {nombre}: {:.3} ms/tick, {:.1}% de pantalla sucia por tick",
            ini.elapsed().as_secs_f64() * 1000.0 / n as f64,
            100.0 * pix as f64 / n as f64 / (w * h) as f64
        );
    }
}

#[test]
fn svg_incremental() {
    incremental(SVG);
}

#[test]
fn cuatro_capas_incremental() {
    incremental(&juntas());
}

fn esc(s: &str) -> Escena {
    Escena::desde_str(s).unwrap()
}

/// Ejecuta el motor hasta `hasta` s; devuelve (t, rects) de cada tick con cambios.
fn ticks(m: &mut Motor, hasta: f64) -> Vec<(f64, Vec<lumen_core::Rect>)> {
    let mut v = Vec::new();
    let mut t = 0.0;
    while t <= hasta {
        let r = m.tick(t);
        if !r.is_empty() {
            v.push((t, r));
        }
        match m.proximo_tick(t) {
            Some(n) => t = n.max(t + 1e-6),
            None => break,
        }
    }
    v
}

#[test]
fn estrellas_pocas_regiones() {
    let e = esc(
        "[[capa]]\ntipo = \"estrellas\"\ncantidad = 400\ntitilan = 0.15\nreordenar_cada = 0\nsemilla = 3\n",
    );
    let (w, h) = (1920u32, 1080u32);
    let mut m = Motor::new(&e, Path::new("."), w, h, 1.0, 10, 1);
    let v = ticks(&mut m, 10.0);
    assert!(v.len() > 10);
    // El primer cuadro es completo; solo cuentan los incrementales.
    let pix: u64 = v[1..]
        .iter()
        .map(|(_, r)| r.iter().map(|r| r.area()).sum::<u64>())
        .sum();
    let media = pix as f64 / (v.len() - 1) as f64;
    let pantalla = (w * h) as f64;
    assert!(
        media < 0.02 * pantalla,
        "media {media} px = {:.2}% de la pantalla",
        100.0 * media / pantalla
    );
}

#[test]
fn estrellas_reordenar() {
    let e = esc(
        "[[capa]]\ntipo = \"estrellas\"\ncantidad = 200\ntitilan = 0\nreordenar_cada = 5\nfps = 10\nsemilla = 3\n",
    );
    let mut m = Motor::new(&e, Path::new("."), 640, 360, 1.0, 10, 1);
    let v = ticks(&mut m, 9.9);
    assert_eq!(v[0].0, 0.0);
    let cambios: Vec<f64> = v[1..].iter().map(|(t, _)| *t).collect();
    assert!(!cambios.is_empty(), "no hay fundido");
    for t in &cambios {
        assert!(
            (5.0..=7.0 + 1e-9).contains(t),
            "cambio fuera de [5, 7]: {t}"
        );
    }
    assert!(cambios.iter().any(|t| *t >= 5.0 && *t < 5.5));
    assert!(cambios.iter().any(|t| (*t - 7.0).abs() < 1e-6));
}

#[test]
fn onda_banda() {
    let e = esc(
        "[[capa]]\ntipo = \"onda\"\ny = 0.5\namplitud = 0.05\nlineas = [ { color = \"#22d3ee\", grosor = 1.5 } ]\nfps = 10\n",
    );
    let mut m = Motor::new(&e, Path::new("."), 640, 360, 1.0, 10, 1);
    let v = ticks(&mut m, 5.0);
    assert!(v.len() > 5);
    // centro 180, amplitud 18, medio halo 3, margen 2 → ±23 (con redondeos, ±25).
    for (t, rects) in &v {
        for r in rects {
            assert!(
                r.y >= 180 - 25 && r.y + r.h as i32 <= 180 + 25,
                "t={t} {r:?}"
            );
            assert_eq!((r.x, r.w), (0, 640), "t={t} {r:?}");
        }
    }
}

#[test]
fn svg_estatica() {
    let e = esc(SVG);
    let mut m = Motor::new(&e, Path::new("."), 640, 360, 1.0, 10, 1);
    assert!(m.avisos().is_empty(), "{:?}", m.avisos());
    m.tick(0.0);
    assert_eq!(m.proximo_tick(0.0), None);
    // La base lleva el SVG: dentro de su rectángulo el píxel ya no es el fondo.
    let (x, y) = (640 * 8 / 10 + 2, 54 + 2);
    let i = ((y * 640 + x) * 4) as usize;
    assert_eq!(&m.marco().data()[i..i + 4], &[255, 0, 0, 255]);

    let falta = esc("[[capa]]\ntipo = \"svg\"\narchivo = \"no-existe.svg\"\n");
    let m = Motor::new(&falta, Path::new("."), 64, 36, 1.0, 10, 1);
    assert!(
        m.avisos().iter().any(|a| a.contains("omitida")),
        "{:?}",
        m.avisos()
    );
    assert_eq!(m.proximo_tick(0.0), None);
}

fn svg_malo(nombre: &str, contenido: &str) -> (std::path::PathBuf, Motor) {
    let dir = std::env::temp_dir().join(format!("lumen-svg-{}-{nombre}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("x.svg"), contenido).unwrap();
    let e = esc("[[capa]]\ntipo = \"svg\"\narchivo = \"x.svg\"\n");
    let m = Motor::new(&e, &dir, 320, 180, 1.0, 10, 1);
    (dir, m)
}

fn omitida(m: &Motor, texto: &str) {
    assert!(
        m.avisos()
            .iter()
            .any(|a| a.contains("omitida") && a.contains(texto)),
        "{:?}",
        m.avisos()
    );
}

#[test]
fn svg_rechaza_filtros() {
    let s = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><filter id="f"><feGaussianBlur stdDeviation="2"/></filter><rect width="10" height="10" filter="url(#f)"/></svg>"##;
    let (d, m) = svg_malo("filtro", s);
    omitida(&m, "filtros");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn svg_rechaza_anidado_profundo() {
    let mut s = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
    for _ in 0..200 {
        s.push_str(r#"<g opacity="0.9">"#);
    }
    s.push_str(r#"<rect width="10" height="10"/>"#);
    for _ in 0..200 {
        s.push_str("</g>");
    }
    s.push_str("</svg>");
    let ini = std::time::Instant::now();
    let (d, m) = svg_malo("anidado", &s);
    assert!(ini.elapsed().as_secs() < 5);
    omitida(&m, "anidados");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn svg_rechaza_demasiados_nodos() {
    let mut s = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
    for _ in 0..10_500 {
        s.push_str(r#"<rect width="1" height="1"/>"#);
    }
    s.push_str("</svg>");
    let (d, m) = svg_malo("nodos", &s);
    omitida(&m, "nodos");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn svg_rechaza_rutas_peligrosas() {
    for ruta in ["/etc/passwd", "../x.svg", "a/../../x.svg"] {
        let e = esc(&format!("[[capa]]\ntipo = \"svg\"\narchivo = \"{ruta}\"\n"));
        let m = Motor::new(&e, Path::new("."), 64, 36, 1.0, 10, 1);
        omitida(&m, "no permitida");
    }
}

#[test]
fn onda_recortes_arbitrarios_exactos() {
    let e = esc(
        "[[capa]]\ntipo = \"onda\"\ny = 0.5\namplitud = 0.1\nlineas = [ { color = \"#22d3ee\", grosor = 1.5 }, { color = \"#a855f7\", grosor = 1.2 } ]\n",
    );
    let (w, h) = (200u32, 120u32);
    let completo = Motor::render_completo(&e, Path::new("."), w, h, 1.0, 1, 3.3);
    let ctx = lumen_core::capa::Contexto {
        ancho: w,
        alto: h,
        escala_px: 1.0,
        semilla: 1,
    };
    let mut c =
        lumen_core::capa::construir_capa(&e.capas[0], &ctx, Path::new("."), &mut Vec::new())
            .unwrap();
    c.actualizar(3.3, &mut Vec::new());
    let mut s = 12345u64;
    let mut r = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    for _ in 0..300 {
        let rect = lumen_core::Rect {
            x: (r() % w as u64) as i32,
            y: (r() % h as u64) as i32,
            w: (r() % 40 + 1) as u32,
            h: (r() % 40 + 1) as u32,
        };
        let Some(rect) = rect.recortar(w, h) else {
            continue;
        };
        let mut lienzo = tiny_skia::Pixmap::new(rect.w, rect.h).unwrap();
        lienzo.fill(tiny_skia::Color::BLACK);
        c.pintar(&mut lienzo, &rect);
        for fy in 0..rect.h {
            for fx in 0..rect.w {
                let a = ((fy * rect.w + fx) * 4) as usize;
                let b = (((rect.y as u32 + fy) * w + rect.x as u32 + fx) * 4) as usize;
                assert_eq!(lienzo.data()[a..a + 4], completo.data()[b..b + 4]);
            }
        }
    }
}
