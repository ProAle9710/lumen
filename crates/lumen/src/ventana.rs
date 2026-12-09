use crate::control::{self, Orden};
use lumen_core::{Config, Escena, Motor, Rect};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

enum Evento {
    Orden(Orden),
    Salir,
}

type Superficie = softbuffer::Surface<Arc<Window>, Arc<Window>>;

struct App {
    cfg: Config,
    inicio: Instant,
    ventana: Option<Arc<Window>>,
    superficie: Option<Superficie>,
    motor: Option<Motor>,
    pausado: bool,
    /// Hay que ejecutar un tick ya (primer cuadro, resize, redibujo, `sigue`).
    pendiente: bool,
    reuso: Reuso,
    /// Error fatal de arranque; `ejecutar` lo devuelve tras salir del bucle.
    error: Option<String>,
}

/// Primera escena `*.toml` de `carpeta` por orden alfabético.
fn primera_escena(carpeta: &Path) -> Option<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(carpeta)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "toml"))
        .collect();
    v.sort();
    v.into_iter().next()
}

fn construir_motor(cfg: &Config, ancho: u32, alto: u32) -> Motor {
    let cargada = match primera_escena(&cfg.carpeta) {
        Some(ruta) => Escena::cargar(&ruta).map(|e| (e, ruta)),
        None => Err(format!(
            "no hay escenas *.toml en {}",
            cfg.carpeta.display()
        )),
    };
    let (esc, dir) = match cargada {
        Ok((e, ruta)) => (e, ruta.parent().map(Path::to_path_buf).unwrap_or_default()),
        Err(e) => {
            eprintln!("lumen: {e}; se muestra un cuadro negro");
            let vacia = Escena::desde_str("").expect("escena vacía válida");
            (vacia, cfg.carpeta.clone())
        }
    };
    let motor = Motor::new(
        &esc,
        &dir,
        ancho,
        alto,
        1.0,
        cfg.fps_max,
        semilla_aleatoria(),
    );
    for a in motor.avisos() {
        eprintln!("lumen: {a}");
    }
    motor
}

/// Semilla aleatoria no nula; se fija al crear el motor para que
/// `redimensionar` conserve el mismo cielo.
fn semilla_aleatoria() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        | 1
}

/// RGBA premultiplicado -> 0RGB. Sobre un fondo opaco (negro), el compuesto de un
/// píxel premultiplicado es directamente sus canales RGB.
fn a_0rgb(p: &[u8]) -> u32 {
    (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
}

fn rect_softbuffer(r: &Rect) -> Option<softbuffer::Rect> {
    Some(softbuffer::Rect {
        x: r.x as u32,
        y: r.y as u32,
        width: NonZeroU32::new(r.w)?,
        height: NonZeroU32::new(r.h)?,
    })
}

/// Vectores reutilizados entre cuadros.
#[derive(Default)]
struct Reuso {
    /// Regiones presentadas en el cuadro anterior (para buffers de edad 2).
    previo: Vec<Rect>,
    zonas: Vec<Rect>,
    dano: Vec<softbuffer::Rect>,
}

/// `false` si el buffer no coincide con el tamaño del motor (hay que repintar entero).
fn presentar(sup: &mut Superficie, motor: &Motor, rects: &[Rect], reuso: &mut Reuso) -> bool {
    let marco = motor.marco();
    let (w, h) = (marco.width(), marco.height());
    let mut buf = match sup.buffer_mut() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("lumen: no se pudo obtener el buffer: {e}");
            return true;
        }
    };
    if buf.len() != (w * h) as usize {
        return false; // el tamaño del buffer aún no coincide con el del motor
    }
    // El contenido del buffer puede ser de cuadros anteriores: según su edad hay
    // que repintar también lo sucio de cuadros previos, o todo si se desconoce.
    let Reuso {
        previo,
        zonas,
        dano,
    } = reuso;
    zonas.clear();
    match buf.age() {
        1 => zonas.extend_from_slice(rects),
        2 => zonas.extend(rects.iter().chain(previo.iter()).copied()),
        _ => zonas.push(motor.rect_total()),
    }
    zonas.retain_mut(|r| match r.recortar(w, h) {
        Some(c) => {
            *r = c;
            true
        }
        None => false,
    });
    let datos = marco.data();
    for r in zonas.iter() {
        for fila in r.y as usize..(r.y as u32 + r.h) as usize {
            let ini = fila * w as usize + r.x as usize;
            let (src, _) = datos[ini * 4..(ini + r.w as usize) * 4].as_chunks::<4>();
            for (d, p) in buf[ini..ini + r.w as usize].iter_mut().zip(src) {
                *d = a_0rgb(p);
            }
        }
    }
    dano.clear();
    dano.extend(zonas.iter().filter_map(rect_softbuffer));
    if let Err(e) = buf.present_with_damage(dano) {
        eprintln!("lumen: no se pudo presentar: {e}");
    }
    previo.clear();
    previo.extend_from_slice(rects);
    true
}

/// Instante de despertar para el tiempo `n` del motor; `Wait` si no es representable.
fn despertar(inicio: Instant, n: f64) -> ControlFlow {
    Duration::try_from_secs_f64(n.max(0.0))
        .ok()
        .filter(|_| n.is_finite())
        .and_then(|d| inicio.checked_add(d))
        .map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
}

impl App {
    fn redimensionar(&mut self, tam: PhysicalSize<u32>) {
        let (Some(nw), Some(nh)) = (NonZeroU32::new(tam.width), NonZeroU32::new(tam.height)) else {
            return;
        };
        let (Some(motor), Some(sup)) = (self.motor.as_mut(), self.superficie.as_mut()) else {
            return;
        };
        let tot = motor.rect_total();
        if (tot.w, tot.h) != (tam.width, tam.height) {
            motor.redimensionar(tam.width, tam.height);
            let _ = sup.resize(nw, nh);
            self.reuso.previo.clear();
        }
        motor.forzar_completo();
        self.pendiente = true;
    }

    fn tiempo(&self) -> f64 {
        self.inicio.elapsed().as_secs_f64()
    }
}

impl ApplicationHandler<Evento> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.ventana.is_some() {
            return;
        }
        let monitor = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next());
        let (mw, mh) = match monitor {
            Some(m) => (m.size().width, m.size().height),
            None => {
                eprintln!("lumen: no se detectó ningún monitor; se usa 1920x1080");
                (1920, 1080)
            }
        };
        let esc = self.cfg.escala as f64;
        let tam = PhysicalSize::new(
            ((mw as f64 * esc).round() as u32).max(1),
            ((mh as f64 * esc).round() as u32).max(1),
        );
        let attrs = Window::default_attributes()
            .with_title("lumen-renderer")
            .with_decorations(false)
            .with_inner_size(tam);
        let ventana = match el.create_window(attrs) {
            Ok(v) => Arc::new(v),
            Err(e) => {
                self.error = Some(format!("no se pudo crear la ventana: {e}"));
                el.exit();
                return;
            }
        };
        let contexto = match softbuffer::Context::new(ventana.clone()) {
            Ok(c) => c,
            Err(e) => {
                self.error = Some(format!("softbuffer: {e}"));
                el.exit();
                return;
            }
        };
        let mut sup = match softbuffer::Surface::new(&contexto, ventana.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(format!("softbuffer: {e}"));
                el.exit();
                return;
            }
        };
        let real = ventana.inner_size();
        let (w, h) = (real.width.max(1), real.height.max(1));
        if let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
            let _ = sup.resize(nw, nh);
        }
        let mut motor = construir_motor(&self.cfg, w, h);
        motor.forzar_completo();
        self.motor = Some(motor);
        self.superficie = Some(sup);
        self.ventana = Some(ventana);
        self.pendiente = true;
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Evento) {
        match ev {
            Evento::Salir => el.exit(),
            Evento::Orden(Orden::Pausa) => self.pausado = true,
            Evento::Orden(Orden::Sigue) => {
                self.pausado = false;
                self.pendiente = true;
            }
            Evento::Orden(o) => eprintln!("lumen: orden {o:?} aceptada (aún sin efecto)"),
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(tam) => self.redimensionar(tam),
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(v) = &self.ventana {
                    let tam = v.inner_size();
                    self.redimensionar(tam);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(m) = self.motor.as_mut() {
                    m.forzar_completo();
                    self.pendiente = true;
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let t = self.tiempo();
        let (Some(motor), Some(sup)) = (self.motor.as_mut(), self.superficie.as_mut()) else {
            return;
        };
        let vence = !self.pausado && motor.proximo_tick(t).is_some_and(|n| n <= t);
        if self.pendiente || vence {
            self.pendiente = false;
            let rects = motor.tick(t);
            if !rects.is_empty() && !presentar(sup, motor, &rects, &mut self.reuso) {
                motor.forzar_completo();
                self.pendiente = true;
            }
        }
        let siguiente = if self.pausado {
            None
        } else {
            motor.proximo_tick(t)
        };
        el.set_control_flow(match siguiente {
            Some(n) => despertar(self.inicio, n),
            None => ControlFlow::Wait,
        });
    }
}

pub fn ejecutar() -> Result<(), String> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => Path::new(&x).to_path_buf(),
        None => {
            Path::new(&std::env::var_os("HOME").ok_or("$HOME no está definido")?).join(".config")
        }
    };
    let ruta_cfg = base.join("lumen/config.toml");
    let (cfg, avisos) = Config::cargar(&ruta_cfg);
    for a in avisos {
        eprintln!("lumen: {a}");
    }
    let el = EventLoop::<Evento>::with_user_event()
        .build()
        .map_err(|e| format!("no se pudo crear el bucle de eventos: {e}"))?;
    el.set_control_flow(ControlFlow::Wait);

    let proxy = el.create_proxy();
    let _socket = match control::ruta_socket() {
        Some(ruta) => {
            let p = proxy.clone();
            match control::escuchar(&ruta, move |o| p.send_event(Evento::Orden(o)).is_ok()) {
                Ok(g) => Some(g),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return Err(e.to_string()),
                Err(e) => {
                    eprintln!("lumen: no se pudo abrir {}: {e}", ruta.display());
                    None
                }
            }
        }
        None => {
            eprintln!("lumen: $XDG_RUNTIME_DIR no está definido; sin socket de control");
            None
        }
    };

    let mut senales = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
    ])
    .map_err(|e| format!("no se pudieron registrar las señales: {e}"))?;
    std::thread::spawn(move || {
        if senales.forever().next().is_some() {
            let _ = proxy.send_event(Evento::Salir);
        }
    });

    let mut app = App {
        cfg,
        inicio: Instant::now(),
        ventana: None,
        superficie: None,
        motor: None,
        pausado: false,
        pendiente: false,
        reuso: Reuso::default(),
        error: None,
    };
    el.run_app(&mut app)
        .map_err(|e| format!("error en el bucle de eventos: {e}"))?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn despertar_tolera_tiempos_absurdos() {
        let ini = Instant::now();
        assert!(matches!(despertar(ini, 1.5), ControlFlow::WaitUntil(_)));
        assert!(matches!(despertar(ini, -3.0), ControlFlow::WaitUntil(_)));
        for malo in [f64::NAN, f64::INFINITY, 1e300] {
            assert!(matches!(despertar(ini, malo), ControlFlow::Wait));
        }
    }
}
