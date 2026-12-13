#[cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;

/// Rect en píxeles físicos del monitor (la misma unidad que `tamano WxH`).
#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectMonitor {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Máximo de rects en una orden `visible`.
pub const MAX_RECTS_VISIBLE: usize = 256;

/// En Windows no hay socket: `Recarga` y `Tamano` no se construyen.
#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Orden {
    Pausa,
    Sigue,
    Siguiente,
    Recarga,
    /// `tamano WxH`: tamaño en px del monitor principal (la extensión lo envía).
    Tamano(u32, u32),
    /// `visible todo|nada|x,y,w,h;...`: zonas del monitor no tapadas por ventanas
    /// (`None` = todo visible).
    Visible(Option<Vec<RectMonitor>>),
    /// Windows: la ventana ya no existe (Explorer se reinició); hay que recrearla.
    #[cfg(windows)]
    VentanaPerdida,
}

/// `WxH` con ambos lados en 1..=16384.
pub fn parsear_tamano(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s
        .trim()
        .to_lowercase()
        .split_once('x')
        .map(|(w, h)| (w.to_owned(), h.to_owned()))?;
    let ok = |n: &u32| (1..=16384).contains(n);
    let (w, h) = (w.parse().ok().filter(ok)?, h.parse().ok().filter(ok)?);
    Some((w, h))
}

/// `todo` -> `None`; `nada` -> `Some([])`; `x,y,w,h;...` con 1..=256 rects
/// (x, y >= 0; w, h >= 1). Cualquier fallo -> `None` externo.
#[cfg_attr(windows, allow(dead_code))]
pub fn parsear_visible(s: &str) -> Option<Option<Vec<RectMonitor>>> {
    let s = s.trim();
    match s {
        "todo" => return Some(None),
        "nada" => return Some(Some(Vec::new())),
        _ => {}
    }
    let mut v = Vec::new();
    for trozo in s.split(';') {
        let mut n = trozo.split(',').map(|n| n.trim().parse::<u32>().ok());
        let (x, y, w, h) = (n.next()??, n.next()??, n.next()??, n.next()??);
        if n.next().is_some() || w == 0 || h == 0 || v.len() >= MAX_RECTS_VISIBLE {
            return None;
        }
        v.push(RectMonitor { x, y, w, h });
    }
    Some(Some(v))
}

#[cfg_attr(windows, allow(dead_code))]
pub fn parsear(linea: &str) -> Option<Orden> {
    let linea = linea.trim().to_lowercase();
    if let Some(resto) = linea.strip_prefix("tamano ") {
        return parsear_tamano(resto).map(|(w, h)| Orden::Tamano(w, h));
    }
    if let Some(resto) = linea.strip_prefix("visible ") {
        return parsear_visible(resto).map(Orden::Visible);
    }
    match linea.as_str() {
        "pausa" => Some(Orden::Pausa),
        "sigue" => Some(Orden::Sigue),
        "siguiente" => Some(Orden::Siguiente),
        "recarga" => Some(Orden::Recarga),
        _ => None,
    }
}

#[cfg(unix)]
/// `$XDG_RUNTIME_DIR/lumen.sock`.
pub fn ruta_socket() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(Path::new(&dir).join("lumen.sock"))
}

#[cfg(unix)]
/// Borra el socket al soltarse, solo si sigue siendo el que creamos.
pub struct Socket {
    ruta: PathBuf,
    id: (u64, u64),
}

#[cfg(unix)]
fn identidad(ruta: &Path) -> Option<(u64, u64)> {
    let m = std::fs::symlink_metadata(ruta).ok()?;
    Some((m.dev(), m.ino()))
}

#[cfg(unix)]
impl Drop for Socket {
    fn drop(&mut self) {
        if identidad(&self.ruta) == Some(self.id) {
            let _ = std::fs::remove_file(&self.ruta);
        }
    }
}

/// Resultado de entregar una orden al bucle.
#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entrega {
    /// Aceptada.
    Ok,
    /// El bucle aún no puede aplicarla: se responde `error` para que el cliente reintente.
    Rechazada,
    /// El bucle ya no existe.
    Cerrado,
}

/// Bytes máximos por línea de orden.
#[cfg(unix)]
const TOPE_LINEA: usize = 32768;
#[cfg(unix)]
const PLAZO: Duration = Duration::from_secs(2);

#[cfg(unix)]
fn atender(mut s: UnixStream, enviar: &(impl Fn(Orden) -> Entrega + ?Sized)) {
    let _ = s.set_read_timeout(Some(PLAZO));
    let _ = s.set_write_timeout(Some(PLAZO));
    let Ok(lectura) = s.try_clone() else { return };
    let mut lector = BufReader::new(lectura);
    let mut linea = String::new();
    loop {
        linea.clear();
        match (&mut lector).take(TOPE_LINEA as u64).read_line(&mut linea) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // Línea cortada por el tope: no se aplica nada y se cierra.
        if !linea.ends_with('\n') && linea.len() >= TOPE_LINEA {
            let _ = s.write_all("orden desconocida\n".as_bytes());
            break;
        }
        let resp = match parsear(&linea) {
            Some(o) => match enviar(o) {
                Entrega::Ok => "ok\n",
                Entrega::Rechazada => "error\n",
                Entrega::Cerrado => break,
            },
            None => "orden desconocida\n",
        };
        if s.write_all(resp.as_bytes()).is_err() {
            break;
        }
    }
}

/// Crea el socket y lanza el hilo que lo atiende (un hilo corto por conexión).
/// Si ya responde otra instancia, error `AddrInUse`; si es un socket huérfano, se borra.
/// `enviar` entrega cada orden al bucle (`Cerrado` si ya no existe).
#[cfg(unix)]
pub fn escuchar(
    ruta: &Path,
    enviar: impl Fn(Orden) -> Entrega + Send + Sync + 'static,
) -> std::io::Result<Socket> {
    if ruta.exists() {
        if UnixStream::connect(ruta).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "ya hay una instancia en ejecución",
            ));
        }
        let _ = std::fs::remove_file(ruta);
    }
    let listener = UnixListener::bind(ruta)?;
    std::fs::set_permissions(ruta, std::fs::Permissions::from_mode(0o600))?;
    let guardia = Socket {
        ruta: ruta.to_path_buf(),
        id: identidad(ruta)
            .ok_or_else(|| std::io::Error::other("socket recién creado ilegible"))?,
    };
    let enviar = Arc::new(enviar);
    std::thread::spawn(move || {
        for conexion in listener.incoming() {
            let Ok(s) = conexion else { continue };
            let e = enviar.clone();
            let _ = std::thread::Builder::new().spawn(move || atender(s, &*e));
        }
    });
    Ok(guardia)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn parsea_ordenes() {
        assert_eq!(parsear("pausa"), Some(Orden::Pausa));
        assert_eq!(parsear("sigue\n"), Some(Orden::Sigue));
        assert_eq!(parsear("  Siguiente  "), Some(Orden::Siguiente));
        assert_eq!(parsear("RECARGA\r\n"), Some(Orden::Recarga));
        assert_eq!(parsear("tamano 1920x1080"), Some(Orden::Tamano(1920, 1080)));
        assert_eq!(parsear(" TAMANO 800X600\n"), Some(Orden::Tamano(800, 600)));
        assert_eq!(parsear("tamano 0x10"), None);
        assert_eq!(parsear("tamano 1920"), None);
        assert_eq!(parsear("tamano axb"), None);
        assert_eq!(parsear(""), None);
        assert_eq!(parsear("pausa ya"), None);
        assert_eq!(parsear("basura"), None);
    }

    #[test]
    fn parsea_visible() {
        let r = |x, y, w, h| RectMonitor { x, y, w, h };
        assert_eq!(parsear("visible todo"), Some(Orden::Visible(None)));
        assert_eq!(
            parsear(" VISIBLE Nada\n"),
            Some(Orden::Visible(Some(vec![])))
        );
        assert_eq!(
            parsear("visible 0,0,100,50"),
            Some(Orden::Visible(Some(vec![r(0, 0, 100, 50)])))
        );
        assert_eq!(
            parsear("visible  1, 2 ,3,4 ; 5,6,7,8 \r\n"),
            Some(Orden::Visible(Some(vec![r(1, 2, 3, 4), r(5, 6, 7, 8)])))
        );
        for mala in [
            "visible",
            "visible ",
            "visible 0,0,0,5",
            "visible 0,0,5,0",
            "visible -1,0,5,5",
            "visible 1,2,3",
            "visible 1,2,3,4,5",
            "visible 1,2,3,4;",
            "visible ;1,2,3,4",
            "visible a,b,c,d",
            "visible 1.5,0,5,5",
            "visible todo;nada",
            "visible todos",
            "visible 99999999999,0,1,1",
        ] {
            assert_eq!(parsear(mala), None, "{mala:?}");
        }
    }

    #[test]
    fn visible_limite_de_rects() {
        let n = |k: usize| format!("visible {}", vec!["0,0,1,1"; k].join(";"));
        let Some(Orden::Visible(Some(v))) = parsear(&n(256)) else {
            panic!("256 rects deben valer");
        };
        assert_eq!(v.len(), 256);
        assert_eq!(parsear(&n(257)), None);
        assert!(parsear(&n(1)).is_some());
    }

    #[test]
    fn linea_cortada_por_el_tope_se_rechaza() {
        let dir = std::env::temp_dir().join(format!("lumen-test-tope-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("lumen.sock");
        let recibidas = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let r2 = recibidas.clone();
        let g = escuchar(&ruta, move |_| {
            r2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Entrega::Ok
        })
        .unwrap();
        let mut c = UnixStream::connect(&ruta).unwrap();
        // Termina justo donde el tope la corta: parecería un `visible` válido.
        let mut l = String::from("visible 1,2,3,4;");
        while l.len() < TOPE_LINEA - 6 {
            l.push_str("1,2,3,4;");
        }
        l.truncate(TOPE_LINEA - 5);
        l.push_str("5,6,7,8");
        l.push_str(&"x".repeat(TOPE_LINEA));
        c.write_all(l.as_bytes()).unwrap();
        let mut r = String::new();
        BufReader::new(&c).read_line(&mut r).unwrap();
        assert_eq!(r, "orden desconocida\n");
        assert_eq!(recibidas.load(std::sync::atomic::Ordering::SeqCst), 0);
        drop(g);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn segunda_instancia_detectada_y_huerfano_reemplazado() {
        let dir = std::env::temp_dir().join(format!("lumen-test-ctl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("lumen.sock");
        let a = escuchar(&ruta, |_| Entrega::Ok).unwrap();
        let e = escuchar(&ruta, |_| Entrega::Ok).err().unwrap();
        assert_eq!(e.kind(), std::io::ErrorKind::AddrInUse);
        // El fallo no debe haber borrado el socket de la primera.
        let mut c = UnixStream::connect(&ruta).unwrap();
        c.write_all(b"pausa\n").unwrap();
        let mut r = String::new();
        BufReader::new(&c).read_line(&mut r).unwrap();
        assert_eq!(r, "ok\n");
        drop(a);
        assert!(!ruta.exists());
        // Huérfano: archivo de socket sin oyente.
        drop(UnixListener::bind(&ruta).unwrap());
        assert!(ruta.exists());
        let b = escuchar(&ruta, |_| Entrega::Ok).unwrap();
        // Un Drop viejo no borra el socket de otra instancia.
        let falso = Socket {
            ruta: ruta.clone(),
            id: (0, 0),
        };
        drop(falso);
        assert!(ruta.exists());
        drop(b);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
