mod control;
mod render_cli;
mod ventana;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = if args.first().map(String::as_str) == Some("render") {
        render_cli::ejecutar(&args[1..])
    } else if args.is_empty() {
        ventana::ejecutar()
    } else {
        Err(format!(
            "argumento desconocido \"{}\"; uso: lumen | lumen render <escena.toml> [opciones]",
            args[0]
        ))
    };
    if let Err(e) = res {
        eprintln!("lumen: {e}");
        std::process::exit(1);
    }
}
