#[cfg(unix)]
use crate::control;
#[cfg(unix)]
use crate::control::Entrega;
use crate::control::{Orden, RectMonitor};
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
    /// Elemento de menú de la bandeja pulsado (su id).
    #[cfg(windows)]
    Bandeja(String),
    /// Carpeta elegida en el diálogo nativo.
    #[cfg(windows)]
    Carpeta(PathBuf),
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
    /// Última región visible recibida (px del monitor); se reconvierte al cambiar el búfer.
    zonas: Option<Vec<RectMonitor>>,
    /// Ya hay rotador y tamaño de monitor: `visible` se puede aplicar (lo lee el hilo del socket).
    listo: Arc<std::sync::atomic::AtomicBool>,
    pausado: bool,
    /// Hay que ejecutar un tick ya (primer cuadro, resize, redibujo, `sigue`).
    pendiente: bool,
    /// El próximo cuadro repinta el marco actual sin avanzar la simulación.
    solo_repintar: bool,
    reuso: Reuso,
    /// Error fatal de arranque; `ejecutar` lo devuelve tras salir del bucle.
    error: Option<String>,
    #[cfg(windows)]
    win: Windows,
}

/// Estado exclusivo de Windows: pausa automática y bandeja.
#[cfg(windows)]
struct Windows {
    auto: Arc<crate::pausa::Estado>,
    bandeja: Option<crate::bandeja::Bandeja>,
    proxy: winit::event_loop::EventLoopProxy<Evento>,
    /// Pausa manual desde la bandeja.
    pausa_manual: bool,
    /// Hay un diálogo de carpeta abierto.
    dialogo: Arc<std::sync::atomic::AtomicBool>,
    /// La ventana ya es hija del WorkerW (y visible).
    enganchada: bool,
    /// Reintentos de enganche pendientes (Explorer aún no está listo).
    reenganche: Option<Reenganche>,
}

/// Plazos de reintento de enganche; nunca se duerme: el bucle despierta con `WaitUntil`.
#[cfg(windows)]
#[derive(Clone, Copy)]
struct Reenganche {
    proximo: Instant,
    limite: Instant,
}

#[cfg(windows)]
const REINTENTO: Duration = Duration::from_millis(500);
#[cfg(windows)]
const LIMITE_REINTENTOS: Duration = Duration::from_secs(60);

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

/// Rects en px del monitor -> px del búfer (`buf`), redondeando hacia fuera;
/// recortados al búfer y sin vacíos.
fn rects_a_buffer(rects: &[RectMonitor], mon: (u32, u32), buf: (u32, u32)) -> Vec<Rect> {
    let (mw, mh) = mon;
    let (mw, mh) = (mw.max(1) as u64, mh.max(1) as u64);
    let (bw, bh) = (buf.0 as u64, buf.1 as u64);
    let eje = |ini: u32, lon: u32, m: u64, b: u64| {
        let a = (ini as u64 * b / m).min(b);
        let z = ((ini as u64 + lon as u64) * b).div_ceil(m).min(b);
        (a, z)
    };
    rects
        .iter()
        .filter_map(|r| {
            let (x0, x1) = eje(r.x, r.w, mw, bw);
            let (y0, y1) = eje(r.y, r.h, mh, bh);
            (x1 > x0 && y1 > y0).then(|| Rect {
                x: x0 as i32,
                y: y0 as i32,
                w: (x1 - x0) as u32,
                h: (y1 - y0) as u32,
            })
        })
        .collect()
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

/// Adelanta el despertar si hay un reintento de enganche antes.
fn con_reintento(cf: ControlFlow, reintento: Option<Instant>) -> ControlFlow {
    match (cf, reintento) {
        (c, None) => c,
        (ControlFlow::WaitUntil(a), Some(b)) => ControlFlow::WaitUntil(a.min(b)),
        (_, Some(b)) => ControlFlow::WaitUntil(b),
    }
}

fn crear_superficie(v: &Arc<Window>) -> Result<Superficie, String> {
    let contexto = softbuffer::Context::new(v.clone()).map_err(|e| format!("softbuffer: {e}"))?;
    let mut sup =
        softbuffer::Surface::new(&contexto, v.clone()).map_err(|e| format!("softbuffer: {e}"))?;
    let real = v.inner_size();
    if let (Some(nw), Some(nh)) = (NonZeroU32::new(real.width), NonZeroU32::new(real.height)) {
        let _ = sup.resize(nw, nh);
    }
    Ok(sup)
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
            // El rotador descarta la región: se reconvierte a la nueva escala de búfer.
            if let (Some(z), Some(mon)) = (self.zonas.as_deref(), self.monitor) {
                rot.fijar_visible(Some(rects_a_buffer(z, mon, (tam.width, tam.height))));
            }
            let _ = sup.resize(nw, nh);
            self.reuso.previo.clear();
        }
        rot.forzar_completo();
        self.pendiente = true;
    }

    /// Tamaño de la ventana: monitor × `escala`.
    fn tamano_ventana(&self, mw: u32, mh: u32) -> PhysicalSize<u32> {
        // TODO(windows): softbuffer/GDI no estira el buffer; sin escala por ahora.
        #[cfg(windows)]
        let esc = 1.0_f64;
        #[cfg(not(windows))]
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
        // Hija del WorkerW: se recoloca; el `Resized` resultante redimensiona el motor.
        #[cfg(windows)]
        if self.win.enganchada {
            crate::plataforma::reposicionar(&v, tam.width, tam.height);
        }
        // Si el sistema no lo aplica al instante, llegará un `Resized`.
        #[cfg(not(windows))]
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

    fn recargar_config(&mut self) {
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
            // La región se conserva: `redimensionar` la reconvierte al nuevo búfer.
            self.aplicar_tamano();
        }
        if let Some(r) = self.rotador.as_mut() {
            r.aplicar_config(&self.cfg, t);
        }
        self.volcar_avisos();
        self.pendiente = true;
        #[cfg(windows)]
        {
            self.win.auto.aplicar(&self.cfg);
            if let Some(b) = &self.win.bandeja {
                b.actualizar(&self.cfg, self.win.pausa_manual);
            }
        }
    }

    /// Escribe `clave = valor` en config.toml; sin vigilante, recarga a mano.
    #[cfg(windows)]
    fn guardar(&mut self, clave: &str, valor: &str) {
        match lumen_core::config::guardar_clave(&self.ruta_cfg, clave, valor) {
            Ok(()) if self.vigilante.is_none() => self.recargar_config(),
            Ok(()) => {}
            Err(e) => eprintln!("lumen: no se pudo guardar la config: {e}"),
        }
    }

    #[cfg(windows)]
    fn accion_bandeja(&mut self, el: &ActiveEventLoop, id: &str) {
        use crate::bandeja::Accion;
        let Some(accion) = crate::bandeja::accion(id) else {
            return;
        };
        // Config esperada tras la acción, para que las marcas del menú no parpadeen.
        let mut esperada = self.cfg.clone();
        match accion {
            Accion::Salir => self.user_event(el, Evento::Salir),
            Accion::Siguiente => self.user_event(el, Evento::Orden(Orden::Siguiente)),
            Accion::Pausa => {
                self.win.pausa_manual = !self.win.pausa_manual;
                self.win.auto.fijar_manual(self.win.pausa_manual);
            }
            Accion::Fps(n) => {
                esperada.fps_max = n;
                self.guardar("fps_max", &n.to_string());
            }
            Accion::Rotar(n) => {
                esperada.rotar_cada = n;
                self.guardar("rotar_cada", &n.to_string());
            }
            Accion::Ahorro => {
                esperada.pausar_ahorro = !esperada.pausar_ahorro;
                self.guardar("pausar_ahorro", &esperada.pausar_ahorro.to_string());
            }
            Accion::Abrir => {
                let _ = std::fs::create_dir_all(&self.cfg.carpeta);
                crate::plataforma::abrir_carpeta(&self.cfg.carpeta);
            }
            Accion::Carpeta => {
                use std::sync::atomic::Ordering::SeqCst;
                // Hilo aparte: el diálogo no debe bloquear el bucle.
                if !self.win.dialogo.swap(true, SeqCst) {
                    let (p, activo) = (self.win.proxy.clone(), self.win.dialogo.clone());
                    let inicio = self.cfg.carpeta.clone();
                    std::thread::spawn(move || {
                        let r = rfd::FileDialog::new()
                            .set_title("Carpeta de escenas de Lumen")
                            .set_directory(inicio)
                            .pick_folder();
                        activo.store(false, SeqCst);
                        if let Some(r) = r {
                            let _ = p.send_event(Evento::Carpeta(r));
                        }
                    });
                }
            }
        }
        if let Some(b) = &self.win.bandeja {
            b.actualizar(&esperada, self.win.pausa_manual);
        }
    }

    fn tiempo(&self) -> f64 {
        self.inicio.elapsed().as_secs_f64()
    }
}

impl App {
    /// Crea la ventana y su superficie. Conserva el `Rotador` si ya existe
    /// (recreación tras reiniciar Explorer).
    fn crear_ventana(&mut self, el: &ActiveEventLoop) {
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
        // Oculta hasta quedar enganchada tras los iconos (nunca como top-level visible).
        #[cfg(windows)]
        let attrs = attrs.with_visible(false);
        let ventana = match el.create_window(attrs) {
            Ok(v) => Arc::new(v),
            Err(e) => {
                self.error = Some(format!("no se pudo crear la ventana: {e}"));
                el.exit();
                return;
            }
        };
        // Región de entrada vacía: aunque la ventana llegara a verse, los clics la
        // atraviesan. En Windows no: winit añadiría WS_EX_LAYERED y una hija layered
        // no se pinta con GDI (el estilo se fija en `enganchar`).
        #[cfg(not(windows))]
        if let Err(e) = ventana.set_cursor_hittest(false) {
            eprintln!("lumen: no se pudo desactivar la entrada de la ventana: {e}");
        }
        #[cfg(windows)]
        {
            if self.cfg.escala != 1.0 && self.rotador.is_none() {
                eprintln!("lumen: `escala` no está soportada en Windows; se usa 1.0");
            }
            // Detrás de los iconos del escritorio; el tamaño real llega con `Resized`.
            self.win.enganchada = crate::plataforma::enganchar(&ventana, mw, mh);
            self.win.reenganche = None;
            if !self.win.enganchada {
                eprintln!("lumen: el escritorio aún no está listo; se reintenta");
                let ahora = Instant::now();
                self.win.reenganche = Some(Reenganche {
                    proximo: ahora + REINTENTO,
                    limite: ahora + LIMITE_REINTENTOS,
                });
            }
            if let Some(h) = crate::plataforma::hwnd_de(&ventana) {
                self.win.auto.fijar_ventana(h as isize);
            }
        }
        let sup = match crear_superficie(&ventana) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e);
                el.exit();
                return;
            }
        };
        let real = ventana.inner_size();
        let (w, h) = (real.width.max(1), real.height.max(1));
        self.reuso.previo.clear();
        self.superficie = Some(sup);
        self.ventana = Some(ventana);
        if self.rotador.is_some() {
            // Misma simulación; solo se repinta el cuadro actual.
            self.redimensionar(real);
            self.solo_repintar = true;
        } else {
            let t = self.tiempo();
            self.rotador = Some(Rotador::new(
                &self.cfg.carpeta,
                &self.cfg,
                w,
                h,
                t,
                semilla_aleatoria(),
            ));
            self.listo
                .store(self.monitor.is_some(), std::sync::atomic::Ordering::SeqCst);
            self.volcar_avisos();
        }
        self.pendiente = true;
    }

    /// Explorer se reinició (o la ventana murió): se suelta todo menos el `Rotador`
    /// y se recrea y reengancha la ventana.
    #[cfg(windows)]
    fn recrear_ventana(&mut self, el: &ActiveEventLoop) {
        eprintln!("lumen: la ventana se perdió (¿Explorer reiniciado?); se recrea");
        self.superficie = None;
        self.ventana = None;
        self.win.enganchada = false;
        self.win.reenganche = None;
        self.win.auto.fijar_ventana(0);
        self.crear_ventana(el);
    }

    /// Reintenta el enganche si toca; devuelve el próximo instante en que despertar.
    #[cfg(windows)]
    fn reintentar_enganche(&mut self) -> Option<Instant> {
        let r = self.win.reenganche?;
        let ahora = Instant::now();
        if ahora < r.proximo {
            return Some(r.proximo);
        }
        let v = self.ventana.clone()?;
        let (mw, mh) = self.monitor?;
        if crate::plataforma::enganchar(&v, mw, mh) {
            self.win.enganchada = true;
            self.win.reenganche = None;
            // Superficie nueva sobre la ventana ya enganchada y repintado completo.
            match crear_superficie(&v) {
                Ok(s) => self.superficie = Some(s),
                Err(e) => eprintln!("lumen: {e}"),
            }
            self.reuso.previo.clear();
            if let Some(r) = self.rotador.as_mut() {
                r.forzar_completo();
            }
            self.solo_repintar = true;
            self.pendiente = true;
            return None;
        }
        if ahora >= r.limite {
            eprintln!(
                "lumen: no se pudo enganchar al escritorio tras 60 s; la ventana queda oculta"
            );
            self.win.reenganche = None;
            return None;
        }
        let proximo = ahora + REINTENTO;
        self.win.reenganche = Some(Reenganche { proximo, ..r });
        Some(proximo)
    }
}

impl ApplicationHandler<Evento> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.ventana.is_none() {
            self.crear_ventana(el);
        }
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
            #[cfg(windows)]
            Evento::Orden(Orden::VentanaPerdida) => {
                if self
                    .ventana
                    .as_ref()
                    .is_some_and(|v| !crate::plataforma::ventana_viva(v))
                {
                    self.recrear_ventana(el);
                }
            }
            Evento::Orden(Orden::Tamano(w, h)) => {
                if self.monitor != Some((w, h)) {
                    self.monitor = Some((w, h));
                    // La región era del monitor anterior: la extensión reenvía la nueva.
                    self.zonas = None;
                    self.aplicar_tamano();
                    if let Some(r) = self.rotador.as_mut() {
                        r.fijar_visible(None);
                    }
                    self.listo
                        .store(self.rotador.is_some(), std::sync::atomic::Ordering::SeqCst);
                    self.pendiente = true;
                }
            }
            Evento::Orden(Orden::Visible(zonas)) => {
                // Si aún no hay rotador o monitor, el hilo del socket ya respondió `error`.
                if let (Some(r), Some(mon)) = (self.rotador.as_mut(), self.monitor) {
                    let tot = r.rect_total();
                    r.fijar_visible(
                        zonas
                            .as_deref()
                            .map(|z| rects_a_buffer(z, mon, (tot.w, tot.h))),
                    );
                    self.zonas = zonas;
                    self.pendiente = true;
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
            Evento::Cambio(Cambio::Config) => self.recargar_config(),
            #[cfg(windows)]
            Evento::Bandeja(id) => self.accion_bandeja(el, &id),
            #[cfg(windows)]
            Evento::Carpeta(ruta) => {
                self.guardar(
                    "carpeta",
                    &lumen_core::config::toml_cadena(&ruta.to_string_lossy()),
                );
            }
        }
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        match ev {
            // El padre (Explorer) murió y arrastró a la ventana.
            #[cfg(windows)]
            WindowEvent::Destroyed => {
                if self.ventana.as_ref().is_some_and(|v| v.id() == id) {
                    self.recrear_ventana(el);
                }
            }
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
        #[cfg(windows)]
        let reintento = self.reintentar_enganche();
        #[cfg(not(windows))]
        let reintento: Option<Instant> = None;
        let t = self.tiempo();
        let (Some(rot), Some(sup)) = (self.rotador.as_mut(), self.superficie.as_mut()) else {
            el.set_control_flow(con_reintento(ControlFlow::Wait, reintento));
            return;
        };
        // En pausa solo se sigue animando un fundido ya empezado.
        let anima = !self.pausado || rot.en_fundido();
        let vence = anima && rot.proximo_tick(t).is_some_and(|n| n <= t);
        if self.pendiente || vence {
            self.pendiente = false;
            // En pausa (o tras reenganchar) se repinta el marco actual sin avanzar
            // la simulación ni iniciar fundidos.
            let sin_avanzar = std::mem::take(&mut self.solo_repintar) || self.pausado;
            let rects = if sin_avanzar && !rot.en_fundido() {
                rot.repintar(t)
            } else {
                rot.tick(t)
            };
            if !rects.is_empty()
                && !presentar(sup, rot.marco(), rot.fundido(), &rects, &mut self.reuso)
            {
                rot.forzar_completo();
                self.pendiente = true;
            }
        }
        let siguiente = if !anima { None } else { rot.proximo_tick(t) };
        self.volcar_avisos();
        let flujo = match siguiente {
            Some(n) => despertar(self.inicio, n),
            None => ControlFlow::Wait,
        };
        el.set_control_flow(con_reintento(flujo, reintento));
    }
}

pub fn ejecutar(monitor: Option<(u32, u32)>) -> Result<(), String> {
    #[cfg(windows)]
    let _instancia = crate::plataforma::instancia_unica()?;
    #[cfg(windows)]
    let ruta_cfg = Path::new(&std::env::var_os("APPDATA").ok_or("%APPDATA% no está definido")?)
        .join("Lumen")
        .join("config.toml");
    // El directorio debe existir para que el vigilante pueda observarlo.
    #[cfg(windows)]
    if let Some(dir) = ruta_cfg.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    #[cfg(unix)]
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => Path::new(&x).to_path_buf(),
        None => {
            Path::new(&std::env::var_os("HOME").ok_or("$HOME no está definido")?).join(".config")
        }
    };
    #[cfg(unix)]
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
    let listo = Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(unix)]
    let listo_socket = listo.clone();
    let proxy_vig = el.create_proxy();
    // En Windows no hay socket de control: la pausa es automática y la bandeja manda.
    #[cfg(unix)]
    let _socket = match control::ruta_socket() {
        Some(ruta) => {
            let p = proxy.clone();
            let listo = listo_socket.clone();
            match control::escuchar(&ruta, move |o| {
                // `visible` con región solo se puede aplicar con rotador y monitor.
                if matches!(o, Orden::Visible(Some(_)))
                    && !listo.load(std::sync::atomic::Ordering::SeqCst)
                {
                    return Entrega::Rechazada;
                }
                if p.send_event(Evento::Orden(o)).is_ok() {
                    Entrega::Ok
                } else {
                    Entrega::Cerrado
                }
            }) {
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

    #[cfg(unix)]
    {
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
    }
    // En Windows no hay señales (Ctrl+C mata el proceso); salir es desde la bandeja.
    #[cfg(windows)]
    let proxy_pausa = proxy.clone();
    #[cfg(windows)]
    let proxy_bandeja = proxy.clone();
    #[cfg(windows)]
    let proxy_cierre = proxy.clone();
    #[cfg(windows)]
    let proxy_app = proxy;
    // Ventana top-level oculta para que el instalador/sesión puedan pedir el cierre.
    #[cfg(windows)]
    crate::plataforma::ventana_cierre(move || {
        let _ = proxy_cierre.send_event(Evento::Salir);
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
    #[cfg(windows)]
    let auto = crate::pausa::Estado::iniciar(&cfg, move |o| {
        proxy_pausa.send_event(Evento::Orden(o)).is_ok()
    });
    #[cfg(windows)]
    let bandeja = match crate::bandeja::Bandeja::new(&cfg, move |id| {
        let _ = proxy_bandeja.send_event(Evento::Bandeja(id));
    }) {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("lumen: sin icono de bandeja: {e}");
            None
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
        zonas: None,
        listo,
        pausado: false,
        pendiente: false,
        solo_repintar: false,
        reuso: Reuso::default(),
        error: None,
        #[cfg(windows)]
        win: Windows {
            auto,
            bandeja,
            proxy: proxy_app,
            pausa_manual: false,
            dialogo: Arc::default(),
            enganchada: false,
            reenganche: None,
        },
    };
    let res = el.run_app(&mut app);
    // Destruir la ventana y obligar a Windows a repintar el fondo real.
    #[cfg(windows)]
    {
        app.superficie = None;
        app.ventana = None;
        app.win.bandeja = None;
        crate::plataforma::restaurar_fondo();
    }
    res.map_err(|e| format!("error en el bucle de eventos: {e}"))?;
    app.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_monitor_a_buffer() {
        let m = |x, y, w, h| RectMonitor { x, y, w, h };
        let r = |x, y, w, h| Rect { x, y, w, h };
        // Búfer a media resolución: se redondea hacia fuera.
        let v = rects_a_buffer(&[m(1, 1, 3, 3), m(0, 0, 100, 100)], (200, 100), (100, 50));
        assert_eq!(v, vec![r(0, 0, 2, 2), r(0, 0, 50, 50)]);
        // Se recorta al búfer y se descartan los vacíos.
        let v = rects_a_buffer(
            &[m(150, 0, 500, 10), m(500, 0, 5, 5)],
            (200, 100),
            (100, 50),
        );
        assert_eq!(v, vec![r(75, 0, 25, 5)]);
        assert_eq!(
            rects_a_buffer(&[m(2, 3, 4, 5)], (10, 10), (10, 10)),
            vec![r(2, 3, 4, 5)]
        );
    }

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
