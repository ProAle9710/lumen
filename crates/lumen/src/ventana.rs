use crate::control::{self, Orden};
use crate::vigilante::{Cambio, Vigilante};
use lumen_core::{mezclar_canal, Config, Rect, Rotador};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

enum Evento {
    Orden(Orden),
    Cambio(Cambio),
    Salir,
}

type Superficie = softbuffer::Surface<Arc<Window>, Arc<Window>>;

struct App {
    cfg: Config,
    ruta_cfg: PathBuf,
    /// Tamaño del monitor principal en px (de `--monitor`/`$LUMEN_MONITOR`,
    /// del comando `tamano` o, si no, del primer monitor detectado).
    monitor: Option<(u32, u32)>,
    vigilante: Option<Vigilante>,
    inicio: Instant,
    ventana: Option<Arc<Window>>,
    superficie: Option<Superficie>,
    rotador: Option<Rotador>,
    pausado: bool,
    /// Hay que ejecutar un tick ya (primer cuadro, resize, redibujo, `sigue`).
    pendiente: bool,
    reuso: Reuso,
    /// Error fatal de arranque; `ejecutar` lo devuelve tras salir del bucle.
    error: Option<String>,
}

/// Semilla base del rotador; de ella salen las semillas de cada carga de escena.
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
fn presentar(
    sup: &mut Superficie,
    marco: &Pixmap,
    fundido: Option<(&Pixmap, f32)>,
    rects: &[Rect],
    reuso: &mut Reuso,
) -> bool {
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
        _ => zonas.push(Rect { x: 0, y: 0, w, h }),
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
            let rango = ini * 4..(ini + r.w as usize) * 4;
            let (src, _) = datos[rango.clone()].as_chunks::<4>();
            let dst = &mut buf[ini..ini + r.w as usize];
            match fundido {
                // Mezcla exacta saliente·(1-a) + entrante·a al convertir.
                Some((cong, a)) => {
                    let (sal, _) = cong.data()[rango].as_chunks::<4>();
                    for ((d, e), s) in dst.iter_mut().zip(src).zip(sal) {
                        let c = |i: usize| mezclar_canal(s[i], e[i], a) as u32;
                        *d = c(0) << 16 | c(1) << 8 | c(2);
                    }
                }
                None => {
                    for (d, p) in dst.iter_mut().zip(src) {
                        *d = a_0rgb(p);
                    }
                }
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
        let (Some(rot), Some(sup)) = (self.rotador.as_mut(), self.superficie.as_mut()) else {
            return;
        };
        let tot = rot.rect_total();
        if (tot.w, tot.h) != (tam.width, tam.height) {
            rot.redimensionar(tam.width, tam.height);
            let _ = sup.resize(nw, nh);
            self.reuso.previo.clear();
        }
        rot.forzar_completo();
        self.pendiente = true;
    }

    /// Tamaño de la ventana: monitor × `escala`.
    fn tamano_ventana(&self, mw: u32, mh: u32) -> PhysicalSize<u32> {
        let esc = self.cfg.escala as f64;
        PhysicalSize::new(
            ((mw as f64 * esc).round() as u32).max(1),
            ((mh as f64 * esc).round() as u32).max(1),
        )
    }

    /// Pide a la ventana el tamaño de `self.monitor` × `escala`.
    fn aplicar_tamano(&mut self) {
        let (Some((mw, mh)), Some(v)) = (self.monitor, self.ventana.clone()) else {
            return;
        };
        let tam = self.tamano_ventana(mw, mh);
        // Si el sistema no lo aplica al instante, llegará un `Resized`.
        if let Some(real) = v.request_inner_size(tam) {
            self.redimensionar(real);
        }
    }

    fn volcar_avisos(&mut self) {
        if let Some(r) = self.rotador.as_mut() {
            for a in r.avisos() {
                eprintln!("lumen: {a}");
            }
        }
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
        // En Wayland `primary_monitor()` devuelve None: la extensión pasa el
        // tamaño con `--monitor`/`tamano`; si no, el primer monitor.
        let (mw, mh) = match self.monitor {
            Some(m) => m,
            None => {
                let monitor = el
                    .primary_monitor()
                    .or_else(|| el.available_monitors().next());
                match monitor {
                    Some(m) => (m.size().width, m.size().height),
                    None => {
                        eprintln!("lumen: no se detectó ningún monitor; se usa 1920x1080");
                        (1920, 1080)
                    }
                }
            }
        };
        self.monitor = Some((mw, mh));
        let tam = self.tamano_ventana(mw, mh);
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
        // Región de entrada vacía: aunque la ventana llegara a verse, los clics la atraviesan.
        if let Err(e) = ventana.set_cursor_hittest(false) {
            eprintln!("lumen: no se pudo desactivar la entrada de la ventana: {e}");
        }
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
        let t = self.tiempo();
        self.rotador = Some(Rotador::new(
            &self.cfg.carpeta,
            &self.cfg,
            w,
            h,
            t,
            semilla_aleatoria(),
        ));
        self.volcar_avisos();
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
            Evento::Orden(Orden::Siguiente) => {
                let t = self.tiempo();
                if let Some(r) = self.rotador.as_mut() {
                    r.siguiente(t);
                }
                self.volcar_avisos();
                self.pendiente = true;
            }
            Evento::Orden(Orden::Recarga) => {
                let t = self.tiempo();
                if let Some(r) = self.rotador.as_mut() {
                    if !r.recargar_lista(t) {
                        r.recargar_actual(t);
                    }
                }
                if let Some(v) = self.vigilante.as_mut() {
                    v.restablecer();
                }
                self.volcar_avisos();
                self.pendiente = true;
            }
            Evento::Orden(Orden::Tamano(w, h)) => {
                if self.monitor != Some((w, h)) {
                    self.monitor = Some((w, h));
                    self.aplicar_tamano();
                }
            }
            Evento::Cambio(Cambio::Carpeta(rutas)) => {
                let t = self.tiempo();
                if let Some(r) = self.rotador.as_mut() {
                    if !r.recargar_lista(t) && r.usa_archivo(&rutas) {
                        r.recargar_actual(t);
                    }
                }
                self.volcar_avisos();
                self.pendiente = true;
            }
            Evento::Cambio(Cambio::Config) => {
                let (cfg, avisos) = match Config::recargar(&self.ruta_cfg) {
                    Ok(r) => r,
                    Err(e) => {
                        // Archivo a medias o roto: se conserva la config actual.
                        eprintln!("lumen: config no recargada, se conserva la actual: {e}");
                        return;
                    }
                };
                for a in avisos {
                    eprintln!("lumen: {a}");
                }
                let t = self.tiempo();
                let escala = cfg.escala != self.cfg.escala;
                let carpeta = cfg.carpeta != self.cfg.carpeta;
                self.cfg = cfg;
                if carpeta {
                    if let Some(v) = self.vigilante.as_mut() {
                        v.cambiar_carpeta(&self.cfg.carpeta);
                    }
                }
                if escala {
                    self.aplicar_tamano();
                }
                if let Some(r) = self.rotador.as_mut() {
                    r.aplicar_config(&self.cfg, t);
                }
                self.volcar_avisos();
                self.pendiente = true;
            }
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
                if let Some(m) = self.rotador.as_mut() {
                    m.forzar_completo();
                    self.pendiente = true;
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let t = self.tiempo();
        let (Some(rot), Some(sup)) = (self.rotador.as_mut(), self.superficie.as_mut()) else {
            return;
        };
        // En pausa solo se sigue animando un fundido ya empezado.
        let anima = !self.pausado || rot.en_fundido();
        let vence = anima && rot.proximo_tick(t).is_some_and(|n| n <= t);
        if self.pendiente || vence {
            self.pendiente = false;
            let rects = rot.tick(t);
            if !rects.is_empty()
                && !presentar(sup, rot.marco(), rot.fundido(), &rects, &mut self.reuso)
            {
                rot.forzar_completo();
                self.pendiente = true;
            }
        }
        let siguiente = if !anima { None } else { rot.proximo_tick(t) };
        self.volcar_avisos();
        el.set_control_flow(match siguiente {
            Some(n) => despertar(self.inicio, n),
            None => ControlFlow::Wait,
        });
    }
}

pub fn ejecutar(monitor: Option<(u32, u32)>) -> Result<(), String> {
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
    let proxy_vig = el.create_proxy();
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

    let vigilante = {
        let p = proxy_vig;
        match Vigilante::new(&cfg.carpeta, &ruta_cfg, move |c| {
            p.send_event(Evento::Cambio(c)).is_ok()
        }) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("lumen: {e}; sin recarga en caliente");
                None
            }
        }
    };
    let mut app = App {
        cfg,
        ruta_cfg,
        monitor,
        vigilante,
        inicio: Instant::now(),
        ventana: None,
        superficie: None,
        rotador: None,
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
