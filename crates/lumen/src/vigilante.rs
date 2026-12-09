//! Vigila la carpeta de escenas y el directorio de `config.toml` con `notify`
//! (inotify en Linux), agrupando eventos durante 300 ms.

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ESPERA: Duration = Duration::from_millis(300);

#[derive(Debug, PartialEq, Eq)]
pub enum Cambio {
    /// Archivos cambiados en la carpeta de escenas (recargar lista y, si
    /// afecta a la actual, recargarla).
    Carpeta(Vec<PathBuf>),
    /// Cambió `config.toml`.
    Config,
}

pub struct Vigilante {
    watcher: RecommendedWatcher,
    carpeta: Arc<Mutex<PathBuf>>,
    dir_cfg: Option<PathBuf>,
}

/// Clasifica rutas de eventos ya agrupados.
fn clasificar(rutas: &[PathBuf], carpeta: &Path, config: &Path) -> (Vec<PathBuf>, bool) {
    let en_carpeta = rutas
        .iter()
        .filter(|r| r.parent() == Some(carpeta))
        // Temporales de escritura atómica (config.toml.tmp): no son escenas.
        .filter(|r| r.extension().is_none_or(|x| x != "tmp"))
        .cloned()
        .collect();
    (en_carpeta, rutas.iter().any(|r| r == config))
}

impl Vigilante {
    /// `enviar` entrega cada cambio al bucle; si devuelve `false` el hilo termina.
    pub fn new(
        carpeta: &Path,
        ruta_cfg: &Path,
        enviar: impl Fn(Cambio) -> bool + Send + 'static,
    ) -> Result<Vigilante, String> {
        let (tx, rx) = channel::<Vec<PathBuf>>();
        let mut watcher = notify::recommended_watcher(move |r: notify::Result<notify::Event>| {
            if let Ok(ev) = r {
                if !matches!(ev.kind, EventKind::Access(_)) {
                    let _ = tx.send(ev.paths);
                }
            }
        })
        .map_err(|e| format!("no se pudo crear el vigilante: {e}"))?;
        let carpeta_c = Arc::new(Mutex::new(carpeta.to_path_buf()));
        if let Err(e) = watcher.watch(carpeta, RecursiveMode::NonRecursive) {
            eprintln!("lumen: no se vigila {}: {e}", carpeta.display());
        }
        // El archivo puede no existir aún: se vigila su directorio.
        let cfg = ruta_cfg.to_path_buf();
        if let Some(dir) = cfg.parent() {
            if let Err(e) = watcher.watch(dir, RecursiveMode::NonRecursive) {
                eprintln!("lumen: no se vigila {}: {e}", dir.display());
            }
        }
        let carpeta_hilo = carpeta_c.clone();
        std::thread::spawn(move || {
            while let Ok(primero) = rx.recv() {
                let mut rutas = primero;
                // Ventana de 300 ms desde el primer evento.
                let fin = std::time::Instant::now() + ESPERA;
                loop {
                    let resto = fin.saturating_duration_since(std::time::Instant::now());
                    match rx.recv_timeout(resto) {
                        Ok(mas) => rutas.extend(mas),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                rutas.sort();
                rutas.dedup();
                let carpeta = carpeta_hilo.lock().map(|c| c.clone()).unwrap_or_default();
                let (en_carpeta, config) = clasificar(&rutas, &carpeta, &cfg);
                if config && !enviar(Cambio::Config) {
                    return;
                }
                if !en_carpeta.is_empty() && !enviar(Cambio::Carpeta(en_carpeta)) {
                    return;
                }
            }
        });
        Ok(Vigilante {
            watcher,
            carpeta: carpeta_c,
            dir_cfg: ruta_cfg.parent().map(Path::to_path_buf),
        })
    }

    /// Vuelve a registrar las vigilancias (cubre una carpeta borrada y recreada).
    pub fn restablecer(&mut self) {
        let Ok(carpeta) = self.carpeta.lock().map(|c| c.clone()) else {
            return;
        };
        for d in std::iter::once(carpeta).chain(self.dir_cfg.clone()) {
            let _ = self.watcher.unwatch(&d);
            if let Err(e) = self.watcher.watch(&d, RecursiveMode::NonRecursive) {
                eprintln!("lumen: no se vigila {}: {e}", d.display());
            }
        }
    }

    /// Deja de vigilar la carpeta anterior y vigila `nueva`.
    pub fn cambiar_carpeta(&mut self, nueva: &Path) {
        let Ok(mut actual) = self.carpeta.lock() else {
            return;
        };
        if *actual == nueva {
            return;
        }
        // No se deja de vigilar el directorio de la config si es el mismo.
        if self.dir_cfg.as_deref() != Some(actual.as_path()) {
            let _ = self.watcher.unwatch(&actual);
        }
        if let Err(e) = self.watcher.watch(nueva, RecursiveMode::NonRecursive) {
            eprintln!("lumen: no se vigila {}: {e}", nueva.display());
        }
        *actual = nueva.to_path_buf();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn clasificar_ignora_tmp() {
        let (c, f) = (Path::new("/c"), Path::new("/c/config.toml"));
        let rutas = [
            PathBuf::from("/c/config.toml.tmp"),
            PathBuf::from("/c/a.toml"),
        ];
        let (en, cfg) = clasificar(&rutas, c, f);
        assert_eq!(en, vec![PathBuf::from("/c/a.toml")]);
        assert!(!cfg);
    }

    #[test]
    fn avisa_de_archivo_nuevo_y_de_config() {
        let d = std::env::temp_dir().join(format!("lumen-test-vig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (esc, cfgdir) = (d.join("escenas"), d.join("cfg"));
        std::fs::create_dir_all(&esc).unwrap();
        std::fs::create_dir_all(&cfgdir).unwrap();
        let cfg = cfgdir.join("config.toml");
        let (tx, rx) = channel();
        let _v = Vigilante::new(&esc, &cfg, move |c| tx.send(c).is_ok()).unwrap();
        std::fs::write(esc.join("a.toml"), "x").unwrap();
        std::fs::write(&cfg, "fps_max = 5").unwrap();
        let mut carpeta = false;
        let mut config = false;
        while let Ok(c) = rx.recv_timeout(Duration::from_secs(10)) {
            match c {
                Cambio::Carpeta(r) => carpeta |= r.iter().any(|p| p.ends_with("a.toml")),
                Cambio::Config => config = true,
            }
            if carpeta && config {
                break;
            }
        }
        assert!(carpeta && config);
        let _ = std::fs::remove_dir_all(&d);
    }
}
