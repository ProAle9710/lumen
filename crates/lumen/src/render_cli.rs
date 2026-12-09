use lumen_core::{Config, Escena, Motor};
use std::path::{Path, PathBuf};
use std::time::Instant;

const MAX_PNG: usize = 300;
const MAX_TICKS: u64 = 1_000_000;
const MAX_SEGUNDOS: f64 = 86_400.0;

struct Opciones {
    escena: PathBuf,
    segundos: f64,
    ancho: u32,
    alto: u32,
    salida: PathBuf,
    semilla: u64,
}

fn valor<T: std::str::FromStr>(flag: &str, v: Option<&String>) -> Result<T, String> {
    let v = v.ok_or_else(|| format!("falta el valor de {flag}"))?;
    v.parse()
        .map_err(|_| format!("valor no válido para {flag}: {v}"))
}

fn parsear(args: &[String]) -> Result<Opciones, String> {
    let mut o = Opciones {
        escena: PathBuf::new(),
        segundos: 10.0,
        ancho: 1920,
        alto: 1080,
        salida: PathBuf::from("./render"),
        semilla: 1,
    };
    let mut escena = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--segundos" => o.segundos = valor(a, it.next())?,
            "--ancho" => o.ancho = valor(a, it.next())?,
            "--alto" => o.alto = valor(a, it.next())?,
            "--salida" => o.salida = valor(a, it.next())?,
            "--semilla" => o.semilla = valor(a, it.next())?,
            f if f.starts_with("--") => return Err(format!("opción desconocida {f}")),
            _ if escena.is_none() => escena = Some(PathBuf::from(a)),
            _ => return Err(format!("argumento sobrante {a}")),
        }
    }
    o.escena = escena.ok_or("uso: lumen render <escena.toml> [--segundos N] [--ancho N] [--alto N] [--salida DIR] [--semilla S]")?;
    if !(o.segundos.is_finite() && o.segundos >= 0.0) || o.ancho == 0 || o.alto == 0 {
        return Err("segundos, ancho y alto deben ser positivos".into());
    }
    if o.segundos > MAX_SEGUNDOS {
        eprintln!("lumen: --segundos limitado a {MAX_SEGUNDOS}");
        o.segundos = MAX_SEGUNDOS;
    }
    Ok(o)
}

pub fn ejecutar(args: &[String]) -> Result<(), String> {
    let o = parsear(args)?;
    let esc = Escena::cargar(&o.escena)?;
    for a in &esc.avisos {
        eprintln!("lumen: {a}");
    }
    let dir = o.escena.parent().unwrap_or(Path::new("."));
    let fps_max = Config::default().fps_max;
    let mut motor = Motor::new(&esc, dir, o.ancho, o.alto, 1.0, fps_max, o.semilla);
    std::fs::create_dir_all(&o.salida)
        .map_err(|e| format!("no se pudo crear {}: {e}", o.salida.display()))?;

    // Una escena estática (sin ticks propios) también produce su primer PNG.
    motor.forzar_completo();
    let (mut ticks, mut presentados, mut pixeles, mut png) = (0u64, 0u64, 0u64, 0usize);
    let mut render_s = 0.0f64;
    let mut t = 0.0f64;
    while t <= o.segundos && ticks < MAX_TICKS {
        let ini = Instant::now();
        let rects = motor.tick(t);
        let dt = ini.elapsed().as_secs_f64();
        ticks += 1;
        if !rects.is_empty() {
            presentados += 1;
            // El primer cuadro (completo) no cuenta en las medias de regiones sucias.
            if presentados > 1 {
                pixeles += rects.iter().map(|r| r.area()).sum::<u64>();
                render_s += dt;
            }
            if png < MAX_PNG {
                png += 1;
                let ruta = o.salida.join(format!("{png:04}.png"));
                motor
                    .marco()
                    .save_png(&ruta)
                    .map_err(|e| format!("no se pudo escribir {}: {e}", ruta.display()))?;
            }
        }
        match motor.proximo_tick(t) {
            Some(n) => t = n.max(t + 1e-6),
            None => break,
        }
    }
    let incrementales = presentados.saturating_sub(1);
    let media = |x: f64| {
        if incrementales > 0 {
            x / incrementales as f64
        } else {
            0.0
        }
    };
    let json = format!(
        "{{\"ticks\":{ticks},\"presentados\":{presentados},\"pixeles_sucios_medio\":{:.1},\"ms_render_medio\":{:.4}}}\n",
        media(pixeles as f64),
        media(render_s * 1000.0)
    );
    let ruta = o.salida.join("resumen.json");
    std::fs::write(&ruta, json).map_err(|e| format!("no se pudo escribir {}: {e}", ruta.display()))
}
