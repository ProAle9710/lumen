#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod bandeja;
mod control;
#[cfg(windows)]
mod pausa;
#[cfg(windows)]
mod plataforma;
mod render_cli;
mod ventana;
mod vigilante;

/// `--monitor WxH` o, si falta, `$LUMEN_MONITOR`; `None` = primer monitor detectado.
fn parsear_monitor(args: &[String]) -> Result<Option<(u32, u32)>, String> {
    let texto = match args {
        [] => std::env::var("LUMEN_MONITOR")
            .ok()
            .filter(|v| !v.is_empty()),
        [_, v] => Some(v.clone()),
        _ => return Err("uso: lumen [--monitor WxH]".into()),
    };
    match texto {
        None => Ok(None),
        Some(t) => control::parsear_tamano(&t)
            .map(Some)
            .ok_or_else(|| format!("tamaño de monitor inválido \"{t}\"; se espera WxH")),
    }
}

fn main() {
    #[cfg(windows)]
    plataforma::iniciar_registro();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = if args.first().map(String::as_str) == Some("render") {
        render_cli::ejecutar(&args[1..])
    } else if args.is_empty() || args[0] == "--monitor" {
        parsear_monitor(&args).and_then(ventana::ejecutar)
    } else {
        Err(format!(
            "argumento desconocido \"{}\"; uso: lumen [--monitor WxH] | lumen render <escena.toml> [opciones]",
            args[0]
        ))
    };
    if let Err(e) = res {
        eprintln!("lumen: {e}");
        std::process::exit(1);
    }
}
