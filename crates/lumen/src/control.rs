use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orden {
    Pausa,
    Sigue,
    Siguiente,
    Recarga,
}

pub fn parsear(linea: &str) -> Option<Orden> {
    match linea.trim().to_lowercase().as_str() {
        "pausa" => Some(Orden::Pausa),
        "sigue" => Some(Orden::Sigue),
        "siguiente" => Some(Orden::Siguiente),
        "recarga" => Some(Orden::Recarga),
        _ => None,
    }
}

/// `$XDG_RUNTIME_DIR/lumen.sock`.
pub fn ruta_socket() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(Path::new(&dir).join("lumen.sock"))
}

/// Borra el socket al soltarse.
pub struct Socket(PathBuf);

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Crea el socket (borrando uno viejo) y lanza el hilo que lo atiende.
/// `enviar` entrega cada orden al bucle; devuelve `false` si el bucle ya no existe.
pub fn escuchar(
    ruta: &Path,
    enviar: impl Fn(Orden) -> bool + Send + 'static,
) -> std::io::Result<Socket> {
    let _ = std::fs::remove_file(ruta);
    let listener = UnixListener::bind(ruta)?;
    let guardia = Socket(ruta.to_path_buf());
    std::thread::spawn(move || {
        for conexion in listener.incoming() {
            let Ok(mut s) = conexion else { continue };
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let Ok(lectura) = s.try_clone() else { continue };
            let mut lector = BufReader::new(lectura);
            let mut linea = String::new();
            loop {
                linea.clear();
                match (&mut lector).take(256).read_line(&mut linea) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let resp = match parsear(&linea) {
                    Some(o) => {
                        if !enviar(o) {
                            return;
                        }
                        "ok\n"
                    }
                    None => "orden desconocida\n",
                };
                if s.write_all(resp.as_bytes()).is_err() {
                    break;
                }
            }
        }
    });
    Ok(guardia)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_ordenes() {
        assert_eq!(parsear("pausa"), Some(Orden::Pausa));
        assert_eq!(parsear("sigue\n"), Some(Orden::Sigue));
        assert_eq!(parsear("  Siguiente  "), Some(Orden::Siguiente));
        assert_eq!(parsear("RECARGA\r\n"), Some(Orden::Recarga));
        assert_eq!(parsear(""), None);
        assert_eq!(parsear("pausa ya"), None);
        assert_eq!(parsear("basura"), None);
    }
}
