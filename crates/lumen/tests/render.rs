use std::process::Command;

#[test]
fn render_parpadeo_crea_pngs_y_resumen() {
    let base = std::env::temp_dir().join(format!("lumen-test-render-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let escena = base.join("prueba.toml");
    std::fs::write(&escena, "[[capa]]\ntipo = \"parpadeo\"\nlado = 20\n").unwrap();
    let salida = base.join("out");
    let st = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .args(["render", escena.to_str().unwrap()])
        .args(["--segundos", "2", "--ancho", "320", "--alto", "180"])
        .args(["--salida", salida.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(st.success());
    assert!(salida.join("0001.png").exists());
    let json = std::fs::read_to_string(salida.join("resumen.json")).unwrap();
    let presentados: u64 = json
        .split("\"presentados\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(presentados > 0, "{json}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn render_escena_estatica_da_primer_png() {
    let base = std::env::temp_dir().join(format!("lumen-test-estatica-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let escena = base.join("vacia.toml");
    std::fs::write(&escena, "").unwrap();
    let salida = base.join("out");
    let st = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .args(["render", escena.to_str().unwrap()])
        .args(["--segundos", "1", "--ancho", "64", "--alto", "64"])
        .args(["--salida", salida.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(st.success());
    assert!(salida.join("0001.png").exists());
    let _ = std::fs::remove_dir_all(&base);
}
