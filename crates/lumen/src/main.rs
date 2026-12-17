#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod bandeja;
mod control;
mod monitores;
#[cfg(windows)]
mod pausa;
#[cfg(windows)]
mod plataforma;
mod render_cli;
mod ventana;
mod vigilante;

/// `--monitor WxH[,WxH...]` o, si falta, `$LUMEN_MONITOR`; `None` = detectar los
/// monitores con winit. Más de `MAX_MONITORES` se recorta con aviso.
fn parsear_monitor(args: &[String]) -> Result<Option<Vec<(u32, u32)>>, String> {
    let texto = match args {
        [] => std::env::var("LUMEN_MONITOR")
            .ok()
            .filter(|v| !v.is_empty()),
        [_, v] => Some(v.clone()),
        _ => return Err("uso: lumen [--monitor WxH[,WxH...]]".into()),
    };
    texto.map_or(Ok(None), |t| parsear_lista(&t).map(Some))
}

fn parsear_lista(t: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut v = control::parsear_lista_tamanos(t)
        .ok_or_else(|| format!("tamaño de monitor inválido \"{t}\"; se espera WxH[,WxH...]"))?;
    if v.len() > control::MAX_MONITORES {
        eprintln!(
            "lumen: {} monitores; se usan solo los primeros {}",
            v.len(),
            control::MAX_MONITORES
        );
        v.truncate(control::MAX_MONITORES);
    }
    Ok(v)
}

fn main() {
    #[cfg(windows)]
    plataforma::iniciar_registro();
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if args.len() == 1 && args[0] == "siguiente" {
        if let Err(e) = plataforma::pedir_siguiente() {
            eprintln!("lumen: {e}");
            std::process::exit(1);
        }
        return;
    }
    let res = if args.first().map(String::as_str) == Some("render") {
        render_cli::ejecutar(&args[1..])
    } else if args.is_empty() || args[0] == "--monitor" {
        parsear_monitor(&args).and_then(ventana::ejecutar)
    } else {
        Err(format!(
            "argumento desconocido \"{}\"; uso: lumen [--monitor WxH[,WxH...]] | lumen render <escena.toml> [opciones]",
            args[0]
        ))
    };
    if let Err(e) = res {
        eprintln!("lumen: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn monitor_uno_o_varios() {
        assert_eq!(
            parsear_monitor(&a(&["--monitor", "1920x1080"])),
            Ok(Some(vec![(1920, 1080)]))
        );
        assert_eq!(
            parsear_monitor(&a(&["--monitor", "1920x1080,1280x720"])),
            Ok(Some(vec![(1920, 1080), (1280, 720)]))
        );
        for mal in ["", "1920", "1920x1080,", "1920x1080,,1x1", "0x5", "a,b"] {
            assert!(parsear_monitor(&a(&["--monitor", mal])).is_err(), "{mal:?}");
        }
        assert!(parsear_monitor(&a(&["--monitor"])).is_err());
        assert!(parsear_monitor(&a(&["--monitor", "1x1", "x"])).is_err());
    }

    #[test]
    fn monitor_se_recorta_al_maximo() {
        let t = ["10x10"; control::MAX_MONITORES + 3].join(",");
        assert_eq!(parsear_lista(&t).unwrap().len(), control::MAX_MONITORES);
    }
}
