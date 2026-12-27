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

/// Máximo de lienzos (monitores) simultáneos.
pub const MAX_LIENZOS: usize = 8;

/// Título de la ventana del monitor `i`. Contrato con la extensión de GNOME:
/// el monitor 0 se llama `lumen-renderer` (compatibilidad) y el resto
/// `lumen-renderer-<i>`; la extensión clona cada ventana en su monitor por el
/// sufijo. El `app_id`/clase es el mismo para todas.
pub fn titulo_ventana(i: usize) -> String {
    if i == 0 {
        "lumen-renderer".into()
    } else {
        format!("lumen-renderer-{i}")
    }
}

/// Un monitor: su ventana, superficie y `Rotador` propios. Todos los lienzos
/// comparten reloj y semilla, así que muestran la misma escena y fundidos.
struct Lienzo {
    ventana: Arc<Window>,
    superficie: Superficie,
    rotador: Rotador,
    /// Tamaño del monitor en px (de `--monitor`, `tamano`, `monitores` o detectado).
    monitor: (u32, u32),
    /// Última región visible recibida (px del monitor); se reconvierte al cambiar el búfer.
    zonas: Option<Vec<RectMonitor>>,
    /// Pausa propia (`pausa <i>`), además de la global.
    pausado: bool,
    /// Pudo perder rotaciones (se reanudó bajo pausa global): al `sigue` global se
    /// realinea con un lienzo activo.
    desfasado: bool,
    /// Hay que ejecutar un tick ya (primer cuadro, resize, redibujo, `sigue`).
    pendiente: bool,
    /// El próximo cuadro repinta el marco actual sin avanzar la simulación.
    solo_repintar: bool,
    reuso: Reuso,
    #[cfg(windows)]
    enganche: Enganche,
}

struct App {
    cfg: Config,
    ruta_cfg: PathBuf,
    /// Tamaños de monitor fijados por `--monitor`/`$LUMEN_MONITOR`/`tamano`/`monitores`
    /// antes de crear las ventanas; `None` = detectar con winit.
    tamanos_previos: Option<Vec<(u32, u32)>>,
    vigilante: Option<Vigilante>,
    inicio: Instant,
    /// Semilla base común: todos los rotadores eligen las mismas escenas.
    semilla: u64,
    lienzos: Vec<Lienzo>,
    /// Número de lienzos listos (lo lee el hilo del socket para rechazar índices).
    listos: Arc<std::sync::atomic::AtomicUsize>,
    /// Pausa global (`pausa`/`sigue` sin índice, ahorro de energía en Windows).
    pausado: bool,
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
    /// Origen (x, y) de cada monitor en pantalla virtual (puede ser negativo), por
    /// índice de lienzo. Falta = (0, 0) (p. ej. con `--monitor` y menos monitores).
    origenes: Vec<(i32, i32)>,
}

/// Estado de enganche al WorkerW de un lienzo.
#[cfg(windows)]
#[derive(Default)]
struct Enganche {
    /// La ventana ya es hija del WorkerW (y visible).
    enganchada: bool,
    /// Reintentos de enganche pendientes (Explorer aún no está listo).
    reenganche: Option<Reenganche>,
}

/// Ventana y superficie recién creadas de un lienzo.
struct Creada {
    ventana: Arc<Window>,
    superficie: Superficie,
    #[cfg(windows)]
    enganche: Enganche,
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
    // Lo sucio de este cuadro y del anterior suele solaparse: unirlo evita
    // convertir dos veces los mismos píxeles (salvo que la unión ocupe más).
    let area = |v: &[Rect]| v.iter().map(|r| r.w as u64 * r.h as u64).sum::<u64>();
    if zonas.len() > 1 {
        let unidas = lumen_core::fusionar(zonas.clone(), lumen_core::motor::MAX_RECTS_TICK);
        if area(&unidas) < area(zonas) {
            *zonas = unidas;
        }
    }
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

impl Lienzo {
    fn redimensionar(&mut self, tam: PhysicalSize<u32>) {
        let (Some(nw), Some(nh)) = (NonZeroU32::new(tam.width), NonZeroU32::new(tam.height)) else {
            return;
        };
        let tot = self.rotador.rect_total();
        if (tot.w, tot.h) != (tam.width, tam.height) {
            self.rotador.redimensionar(tam.width, tam.height);
            // El rotador descarta la región: se reconvierte a la nueva escala de búfer.
            if let Some(z) = self.zonas.as_deref() {
                self.rotador.fijar_visible(Some(rects_a_buffer(
                    z,
                    self.monitor,
                    (tam.width, tam.height),
                )));
            }
            let _ = self.superficie.resize(nw, nh);
            self.reuso.previo.clear();
        }
        self.rotador.forzar_completo();
        self.pendiente = true;
    }
}

impl App {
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

    /// Pide a la ventana del lienzo `i` el tamaño de su monitor × `escala`.
    fn aplicar_tamano(&mut self, i: usize) {
        let Some((mw, mh)) = self.lienzos.get(i).map(|l| l.monitor) else {
            return;
        };
        let tam = self.tamano_ventana(mw, mh);
        // Hija del WorkerW: se recoloca; el `Resized` resultante redimensiona el motor.
        #[cfg(windows)]
        if self.lienzos[i].enganche.enganchada {
            let r = self.rect_lienzo(i, tam.width, tam.height);
            crate::plataforma::reposicionar(&self.lienzos[i].ventana, &r);
        }
        // Si el sistema no lo aplica al instante, llegará un `Resized`.
        #[cfg(not(windows))]
        if let Some(real) = self.lienzos[i].ventana.request_inner_size(tam) {
            self.lienzos[i].redimensionar(real);
        }
    }

    /// Rect del monitor `i` en pantalla virtual con tamaño `w`x`h`.
    #[cfg(windows)]
    fn rect_lienzo(&self, i: usize, w: u32, h: u32) -> crate::monitores::RectV {
        let (x, y) = self.win.origenes.get(i).copied().unwrap_or((0, 0));
        crate::monitores::RectV {
            x,
            y,
            w: w.min(i32::MAX as u32) as i32,
            h: h.min(i32::MAX as u32) as i32,
        }
    }

    /// Los avisos se imprimen una vez (los del primer lienzo que tenga); los de los
    /// demás son repetidos y se descartan.
    fn volcar_avisos(&mut self) {
        let mut hechos = false;
        for l in &mut self.lienzos {
            let avisos = l.rotador.avisos();
            if !hechos && !avisos.is_empty() {
                hechos = true;
                for a in avisos {
                    eprintln!("lumen: {a}");
                }
            }
        }
    }

    fn marcar_pendiente(&mut self) {
        for l in &mut self.lienzos {
            l.pendiente = true;
        }
    }

    fn publicar_listos(&self) {
        self.listos
            .store(self.lienzos.len(), std::sync::atomic::Ordering::SeqCst);
    }

    /// Tamaños de monitor al arrancar: los fijados por CLI/`tamano`, o los que
    /// enumera winit (el principal primero), o 1920x1080 si no hay nada.
    fn tamanos_iniciales(&mut self, el: &ActiveEventLoop) -> Vec<(u32, u32)> {
        // Windows: manda la enumeración Win32 (principal primero, rects virtuales con
        // origen); winit solo se usa si falla. `--monitor` fija los tamaños pero los
        // orígenes salen igualmente de Win32.
        #[cfg(windows)]
        {
            let mons = crate::plataforma::monitores();
            self.win.origenes = mons.iter().map(|r| (r.x, r.y)).collect();
            if let Some(v) = self.tamanos_previos.take() {
                return v;
            }
            if !mons.is_empty() {
                return mons.iter().map(|r| r.tamano()).collect();
            }
        }
        if let Some(v) = self.tamanos_previos.take() {
            return v;
        }
        // En Wayland `primary_monitor()` devuelve None: la extensión pasa los
        // tamaños con `--monitor`/`tamano`.
        let principal = el.primary_monitor();
        let mut mons: Vec<_> = el.available_monitors().collect();
        if let Some(p) = principal.as_ref() {
            if let Some(pos) = mons.iter().position(|m| m == p) {
                mons.swap(0, pos);
            } else {
                mons.insert(0, p.clone());
            }
        }
        let mut v: Vec<(u32, u32)> = mons
            .iter()
            .map(|m| (m.size().width.max(1), m.size().height.max(1)))
            .collect();
        if v.len() > MAX_LIENZOS {
            eprintln!(
                "lumen: {} monitores; se usan solo los primeros {MAX_LIENZOS}",
                v.len()
            );
            v.truncate(MAX_LIENZOS);
        }
        if v.is_empty() {
            eprintln!("lumen: no se detectó ningún monitor; se usa 1920x1080");
            v.push((1920, 1080));
        }
        v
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
            for i in 0..self.lienzos.len() {
                self.aplicar_tamano(i);
            }
        }
        // Mismo `t` para todos: siguen sincronizados.
        for l in &mut self.lienzos {
            l.rotador.aplicar_config(&self.cfg, t);
        }
        self.volcar_avisos();
        self.marcar_pendiente();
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
    /// Crea la ventana y la superficie del monitor `i` (tamaño de monitor `mw`x`mh`).
    fn crear_ventana(
        &mut self,
        el: &ActiveEventLoop,
        i: usize,
        mw: u32,
        mh: u32,
    ) -> Result<Creada, String> {
        let tam = self.tamano_ventana(mw, mh);
        let attrs = Window::default_attributes()
            .with_title(titulo_ventana(i))
            .with_decorations(false)
            .with_inner_size(tam);
        // Oculta hasta quedar enganchada tras los iconos (nunca como top-level visible).
        #[cfg(windows)]
        let attrs = attrs.with_visible(false);
        let ventana = Arc::new(
            el.create_window(attrs)
                .map_err(|e| format!("no se pudo crear la ventana: {e}"))?,
        );
        // Región de entrada vacía: aunque la ventana llegara a verse, los clics la
        // atraviesan. En Windows no: winit añadiría WS_EX_LAYERED y una hija layered
        // no se pinta con GDI (el estilo se fija en `enganchar`).
        #[cfg(not(windows))]
        if let Err(e) = ventana.set_cursor_hittest(false) {
            eprintln!("lumen: no se pudo desactivar la entrada de la ventana: {e}");
        }
        // Windows: cada ventana `i` se engancha al WorkerW sobre su monitor.
        #[cfg(windows)]
        let mut enganche = Enganche::default();
        #[cfg(windows)]
        {
            if i == 0 && self.cfg.escala != 1.0 && self.lienzos.is_empty() {
                eprintln!("lumen: `escala` no está soportada en Windows; se usa 1.0");
            }
            // Detrás de los iconos del escritorio; el tamaño real llega con `Resized`.
            let rect = self.rect_lienzo(i, mw, mh);
            enganche.enganchada = crate::plataforma::enganchar(&ventana, &rect);
            if !enganche.enganchada {
                eprintln!("lumen: el escritorio aún no está listo; se reintenta (monitor {i})");
                let ahora = Instant::now();
                enganche.reenganche = Some(Reenganche {
                    proximo: ahora + REINTENTO,
                    limite: ahora + LIMITE_REINTENTOS,
                });
            }
            if let Some(h) = crate::plataforma::hwnd_de(&ventana) {
                self.win.auto.fijar_ventana(i, h as isize);
            }
        }
        let superficie = crear_superficie(&ventana)?;
        Ok(Creada {
            ventana,
            superficie,
            #[cfg(windows)]
            enganche,
        })
    }

    /// Crea un lienzo nuevo (ventana + rotador). Si ya hay otro, copia su escena
    /// y reloj de rotación para que empiecen sincronizados.
    fn crear_lienzo(
        &mut self,
        el: &ActiveEventLoop,
        i: usize,
        monitor: (u32, u32),
    ) -> Result<Lienzo, String> {
        let Creada {
            ventana,
            superficie,
            #[cfg(windows)]
            enganche,
        } = self.crear_ventana(el, i, monitor.0, monitor.1)?;
        let real = ventana.inner_size();
        let t = self.tiempo();
        let mut rotador = Rotador::new(
            &self.cfg.carpeta,
            &self.cfg,
            real.width.max(1),
            real.height.max(1),
            t,
            self.semilla,
        );
        // Referencia de sincronía: un lienzo activo (no en pausa propia), si no el 0.
        if let Some(par) =
            referencia(&self.lienzos, None).or((!self.lienzos.is_empty()).then_some(0))
        {
            rotador.sincronizar_con(&self.lienzos[par].rotador, false, t);
        }
        Ok(Lienzo {
            ventana,
            superficie,
            rotador,
            monitor,
            zonas: None,
            pausado: false,
            desfasado: false,
            pendiente: true,
            solo_repintar: false,
            reuso: Reuso::default(),
            #[cfg(windows)]
            enganche,
        })
    }

    /// Crea los lienzos que faltan hasta `tamanos.len()`.
    fn anadir_lienzos(&mut self, el: &ActiveEventLoop, tamanos: &[(u32, u32)]) {
        for (i, &m) in tamanos.iter().enumerate().skip(self.lienzos.len()) {
            match self.crear_lienzo(el, i, m) {
                Ok(l) => self.lienzos.push(l),
                Err(e) => {
                    if i == 0 {
                        self.error = Some(e);
                        el.exit();
                    } else {
                        eprintln!("lumen: monitor {i}: {e}");
                    }
                    break;
                }
            }
        }
        self.volcar_avisos();
        self.publicar_listos();
    }

    /// Aplica un tamaño de monitor al lienzo `i` sin tocar los demás.
    fn fijar_tamano(&mut self, i: usize, w: u32, h: u32) {
        let Some(l) = self.lienzos.get_mut(i) else {
            return;
        };
        if l.monitor == (w, h) {
            return;
        }
        l.monitor = (w, h);
        // La región era del monitor anterior: la extensión reenvía la nueva.
        l.zonas = None;
        l.rotador.fijar_visible(None);
        l.pendiente = true;
        self.aplicar_tamano(i);
    }

    /// Reconfigura la lista completa de monitores. Los lienzos conservados se
    /// restablecen (`restablecer`), aunque conserven índice y tamaño.
    /// Contrato con la extensión: los lienzos conservados pierden región visible y
    /// pausa propia (ver `control.rs`); la extensión las reenvía.
    fn fijar_monitores(&mut self, el: &ActiveEventLoop, tamanos: Vec<(u32, u32)>) {
        self.lienzos.truncate(tamanos.len());
        self.publicar_listos();
        let t = self.tiempo();
        for (i, &(w, h)) in tamanos.iter().enumerate().take(self.lienzos.len()) {
            self.fijar_tamano(i, w, h);
            self.restablecer(i, t);
        }
        self.anadir_lienzos(el, &tamanos);
    }

    /// Windows: reconfigura los monitores con sus rects en pantalla virtual. Igual
    /// que `fijar_monitores`: los lienzos conservados se restablecen (pierden región
    /// y pausa propia; el motor y el tamaño no se reinician si no cambiaron) y solo
    /// se recolocan si cambió su origen.
    #[cfg(windows)]
    fn fijar_monitores_rects(&mut self, el: &ActiveEventLoop, mons: Vec<crate::monitores::RectV>) {
        let viejos = std::mem::replace(
            &mut self.win.origenes,
            mons.iter().map(|r| (r.x, r.y)).collect(),
        );
        let tamanos: Vec<(u32, u32)> = mons.iter().map(|r| r.tamano()).collect();
        self.lienzos.truncate(tamanos.len());
        self.publicar_listos();
        let t = self.tiempo();
        for (i, &(w, h)) in tamanos.iter().enumerate().take(self.lienzos.len()) {
            self.restablecer(i, t);
            if self.lienzos[i].monitor != (w, h) {
                self.fijar_tamano(i, w, h);
            } else if viejos.get(i) != self.win.origenes.get(i)
                && self.lienzos[i].enganche.enganchada
            {
                let r = self.rect_lienzo(i, w, h);
                crate::plataforma::reposicionar(&self.lienzos[i].ventana, &r);
            }
        }
        self.anadir_lienzos(el, &tamanos);
    }

    /// Reanuda el lienzo `i` (ya sin pausa propia); ver `reanudar_lienzo`.
    fn reanudar(&mut self, i: usize, t: f64) {
        reanudar_lienzo(&mut self.lienzos, self.pausado, i, t);
    }

    /// Estado que se pierde tras `monitores`/`tamano` en el lienzo `i`: región
    /// visible y pausa propia (si estaba en pausa se reanuda y se re-sincroniza).
    fn restablecer(&mut self, i: usize, t: f64) {
        restablecer_lienzo(&mut self.lienzos, self.pausado, i, t);
        if let Some(l) = self.lienzos.get_mut(i) {
            l.zonas = None;
            l.pendiente = true;
        }
    }

    /// Explorer se reinició (o la ventana murió): se suelta ventana y superficie del
    /// lienzo `i`, conservando su `Rotador`, y se recrea y reengancha.
    #[cfg(windows)]
    fn recrear_ventana(&mut self, el: &ActiveEventLoop, i: usize) {
        eprintln!("lumen: la ventana del monitor {i} se perdió (¿Explorer reiniciado?); se recrea");
        self.win.auto.fijar_ventana(i, 0);
        let Some(mon) = self.lienzos.get(i).map(|l| l.monitor) else {
            return;
        };
        match self.crear_ventana(el, i, mon.0, mon.1) {
            Ok(c) => {
                let real = c.ventana.inner_size();
                let l = &mut self.lienzos[i];
                l.ventana = c.ventana;
                l.superficie = c.superficie;
                l.enganche = c.enganche;
                l.reuso.previo.clear();
                // Misma simulación; solo se repinta el cuadro actual.
                l.redimensionar(real);
                l.solo_repintar = true;
                l.pendiente = true;
            }
            Err(e) if i == 0 => {
                self.error = Some(e);
                el.exit();
            }
            // Un monitor secundario sin ventana no tumba la app (como en `anadir_lienzos`).
            Err(e) => eprintln!("lumen: monitor {i}: {e}"),
        }
    }

    /// Reintenta el enganche de cada lienzo pendiente si toca; devuelve el próximo
    /// instante en que despertar.
    #[cfg(windows)]
    fn reintentar_enganche(&mut self) -> Option<Instant> {
        let ahora = Instant::now();
        let mut despertar: Option<Instant> = None;
        for i in 0..self.lienzos.len() {
            let Some(r) = self.lienzos[i].enganche.reenganche else {
                continue;
            };
            if ahora < r.proximo {
                despertar = Some(despertar.map_or(r.proximo, |d| d.min(r.proximo)));
                continue;
            }
            let (mw, mh) = self.lienzos[i].monitor;
            let rect = self.rect_lienzo(i, mw, mh);
            let l = &mut self.lienzos[i];
            let v = l.ventana.clone();
            if crate::plataforma::enganchar(&v, &rect) {
                l.enganche.enganchada = true;
                l.enganche.reenganche = None;
                // Superficie nueva sobre la ventana ya enganchada y repintado completo.
                match crear_superficie(&v) {
                    Ok(s) => l.superficie = s,
                    Err(e) => eprintln!("lumen: {e}"),
                }
                l.reuso.previo.clear();
                l.rotador.forzar_completo();
                l.solo_repintar = true;
                l.pendiente = true;
            } else if ahora >= r.limite {
                eprintln!(
                    "lumen: no se pudo enganchar el monitor {i} al escritorio tras 60 s; la ventana queda oculta"
                );
                l.enganche.reenganche = None;
            } else {
                let proximo = ahora + REINTENTO;
                l.enganche.reenganche = Some(Reenganche { proximo, ..r });
                despertar = Some(despertar.map_or(proximo, |d| d.min(proximo)));
            }
        }
        despertar
    }
}

impl ApplicationHandler<Evento> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.lienzos.is_empty() {
            let tamanos = self.tamanos_iniciales(el);
            self.anadir_lienzos(el, &tamanos);
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Evento) {
        match ev {
            Evento::Salir => el.exit(),
            Evento::Orden(Orden::Pausa) => self.pausado = true,
            Evento::Orden(Orden::Sigue) => {
                self.pausado = false;
                let t = self.tiempo();
                sigue_global(&mut self.lienzos, t);
                self.marcar_pendiente();
            }
            Evento::Orden(Orden::PausaEn(i)) => {
                if let Some(l) = self.lienzos.get_mut(i) {
                    l.pausado = true;
                }
            }
            Evento::Orden(Orden::SigueEn(i)) => {
                if self.lienzos.get(i).is_some_and(|l| l.pausado) {
                    self.lienzos[i].pausado = false;
                    let t = self.tiempo();
                    self.reanudar(i, t);
                    self.lienzos[i].pendiente = true;
                }
            }
            Evento::Orden(Orden::Siguiente) => {
                let t = self.tiempo();
                for l in &mut self.lienzos {
                    l.rotador.siguiente(t);
                }
                self.volcar_avisos();
                self.marcar_pendiente();
            }
            Evento::Orden(Orden::Recarga) => {
                let t = self.tiempo();
                for l in &mut self.lienzos {
                    if !l.rotador.recargar_lista(t) {
                        l.rotador.recargar_actual(t);
                    }
                }
                if let Some(v) = self.vigilante.as_mut() {
                    v.restablecer();
                }
                self.volcar_avisos();
                self.marcar_pendiente();
            }
            #[cfg(windows)]
            Evento::Orden(Orden::VentanaPerdida) => {
                for i in 0..self.lienzos.len() {
                    if !crate::plataforma::ventana_viva(&self.lienzos[i].ventana) {
                        self.recrear_ventana(el, i);
                    }
                }
            }
            #[cfg(windows)]
            Evento::Orden(Orden::MonitoresRects(v)) => {
                if self.lienzos.is_empty() {
                    self.win.origenes = v.iter().map(|r| (r.x, r.y)).collect();
                    self.tamanos_previos = Some(v.iter().map(|r| r.tamano()).collect());
                } else {
                    self.fijar_monitores_rects(el, v);
                }
            }
            Evento::Orden(Orden::Tamano(w, h)) => self.tamano_orden(0, w, h),
            Evento::Orden(Orden::TamanoEn(i, w, h)) => self.tamano_orden(i, w, h),
            Evento::Orden(Orden::Monitores(v)) => {
                if self.lienzos.is_empty() {
                    self.tamanos_previos = Some(v);
                } else {
                    self.fijar_monitores(el, v);
                }
            }
            Evento::Orden(Orden::Visible(zonas)) => self.visible_orden(0, zonas),
            Evento::Orden(Orden::VisibleEn(i, zonas)) => self.visible_orden(i, zonas),
            Evento::Cambio(Cambio::Carpeta(rutas)) => {
                let t = self.tiempo();
                for l in &mut self.lienzos {
                    if !l.rotador.recargar_lista(t) && l.rotador.usa_archivo(&rutas) {
                        l.rotador.recargar_actual(t);
                    }
                }
                self.volcar_avisos();
                self.marcar_pendiente();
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
            WindowEvent::CloseRequested => el.exit(),
            // El padre (Explorer) murió y arrastró a la ventana.
            #[cfg(windows)]
            WindowEvent::Destroyed => {
                if let Some(i) = self.lienzos.iter().position(|l| l.ventana.id() == id) {
                    self.recrear_ventana(el, i);
                }
            }
            WindowEvent::Resized(tam) => {
                if let Some(l) = self.lienzos.iter_mut().find(|l| l.ventana.id() == id) {
                    l.redimensionar(tam);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(l) = self.lienzos.iter_mut().find(|l| l.ventana.id() == id) {
                    let tam = l.ventana.inner_size();
                    l.redimensionar(tam);
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(l) = self.lienzos.iter_mut().find(|l| l.ventana.id() == id) {
                    l.rotador.forzar_completo();
                    l.pendiente = true;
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
        let global = self.pausado;
        let mut siguiente: Option<f64> = None;
        for l in &mut self.lienzos {
            // En pausa (global o propia) solo se sigue animando un fundido ya empezado.
            let pausa = global || l.pausado;
            let anima = !pausa || l.rotador.en_fundido();
            let vence = anima && l.rotador.proximo_tick(t).is_some_and(|n| n <= t);
            if l.pendiente || vence {
                l.pendiente = false;
                // En pausa (o tras reenganchar) se repinta el marco actual sin avanzar
                // la simulación ni iniciar fundidos.
                let sin_avanzar = std::mem::take(&mut l.solo_repintar) || pausa;
                let rects = if sin_avanzar && !l.rotador.en_fundido() {
                    l.rotador.repintar(t)
                } else {
                    l.rotador.tick(t)
                };
                if !rects.is_empty()
                    && !presentar(
                        &mut l.superficie,
                        l.rotador.marco(),
                        l.rotador.fundido(),
                        &rects,
                        &mut l.reuso,
                    )
                {
                    l.rotador.forzar_completo();
                    l.pendiente = true;
                }
            }
            // Solo cuentan los lienzos activos para el despertar.
            if anima {
                if let Some(n) = l.rotador.proximo_tick(t) {
                    siguiente = Some(siguiente.map_or(n, |s| s.min(n)));
                }
            }
        }
        self.volcar_avisos();
        let flujo = match siguiente {
            Some(n) => despertar(self.inicio, n),
            None => ControlFlow::Wait,
        };
        el.set_control_flow(con_reintento(flujo, reintento));
    }
}

impl App {
    fn tamano_orden(&mut self, i: usize, w: u32, h: u32) {
        if self.lienzos.is_empty() {
            // Aún sin ventanas: el tamaño se usa al crearlas.
            let v = self.tamanos_previos.get_or_insert_with(Vec::new);
            if i < v.len() {
                v[i] = (w, h);
            } else if i == v.len() {
                v.push((w, h));
            }
            return;
        }
        self.fijar_tamano(i, w, h);
        let t = self.tiempo();
        self.restablecer(i, t);
    }

    fn visible_orden(&mut self, i: usize, zonas: Option<Vec<RectMonitor>>) {
        // Si el lienzo aún no existe, el hilo del socket ya respondió `error`.
        let Some(l) = self.lienzos.get_mut(i) else {
            return;
        };
        let tot = l.rotador.rect_total();
        l.rotador.fijar_visible(
            zonas
                .as_deref()
                .map(|z| rects_a_buffer(z, l.monitor, (tot.w, tot.h))),
        );
        l.zonas = zonas;
        l.pendiente = true;
    }
}

pub fn ejecutar(monitores: Option<Vec<(u32, u32)>>) -> Result<(), String> {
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
    let listos = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    #[cfg(unix)]
    let listos_socket = listos.clone();
    let proxy_vig = el.create_proxy();
    // En Windows no hay socket de control: la pausa es automática y la bandeja manda.
    #[cfg(unix)]
    let _socket = match control::ruta_socket() {
        Some(ruta) => {
            let p = proxy.clone();
            let listos = listos_socket.clone();
            match control::escuchar(&ruta, move |o| {
                // Índice de monitor fuera de rango (o `visible` con región antes de
                // tener lienzos) -> `error`.
                let n = listos.load(std::sync::atomic::Ordering::SeqCst);
                if !control::indice_valido(&o, n) {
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
    crate::plataforma::ventana_cierre(move |m| {
        let _ = proxy_cierre.send_event(match m {
            crate::plataforma::Mensaje::Salir => Evento::Salir,
            crate::plataforma::Mensaje::Siguiente => Evento::Orden(Orden::Siguiente),
        });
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
        tamanos_previos: monitores,
        vigilante,
        inicio: Instant::now(),
        semilla: semilla_aleatoria(),
        lienzos: Vec::new(),
        listos,
        pausado: false,
        error: None,
        #[cfg(windows)]
        win: Windows {
            auto,
            bandeja,
            proxy: proxy_app,
            pausa_manual: false,
            dialogo: Arc::default(),
            origenes: Vec::new(),
        },
    };
    let res = el.run_app(&mut app);
    // Destruir la ventana y obligar a Windows a repintar el fondo real.
    #[cfg(windows)]
    {
        app.lienzos.clear();
        app.win.bandeja = None;
        crate::plataforma::restaurar_fondo();
    }
    res.map_err(|e| format!("error en el bucle de eventos: {e}"))?;
    app.error.map_or(Ok(()), Err)
}

/// Lo que la lógica de sincronía necesita de un lienzo (separado para probarla sin ventanas).
trait Sinc {
    fn rotador(&self) -> &Rotador;
    fn rotador_mut(&mut self) -> &mut Rotador;
    fn pausado(&self) -> bool;
    fn fijar_pausado(&mut self, p: bool);
    fn desfasado(&self) -> bool;
    fn fijar_desfasado(&mut self, d: bool);
}

impl Sinc for Lienzo {
    fn rotador(&self) -> &Rotador {
        &self.rotador
    }
    fn rotador_mut(&mut self) -> &mut Rotador {
        &mut self.rotador
    }
    fn pausado(&self) -> bool {
        self.pausado
    }
    fn fijar_pausado(&mut self, p: bool) {
        self.pausado = p;
    }
    fn desfasado(&self) -> bool {
        self.desfasado
    }
    fn fijar_desfasado(&mut self, d: bool) {
        self.desfasado = d;
    }
}

/// Lienzo de referencia de sincronía (distinto de `excluir`): activo (sin pausa
/// propia) y, si se puede, no desfasado.
fn referencia<L: Sinc>(ls: &[L], excluir: Option<usize>) -> Option<usize> {
    let vale = |j: &usize| Some(*j) != excluir && !ls[*j].pausado();
    (0..ls.len())
        .find(|j| vale(j) && !ls[*j].desfasado())
        .or_else(|| (0..ls.len()).find(vale))
}

/// Reanuda el lienzo `i` (su `pausado` ya es `false`). Con pausa global no puede
/// alinearse aún: queda `desfasado` hasta el `sigue` global. Si no, se alinea con la
/// referencia mediante un fundido desde su último cuadro (sin salto visible).
fn reanudar_lienzo<L: Sinc>(ls: &mut [L], global: bool, i: usize, t: f64) {
    if global {
        ls[i].fijar_desfasado(true);
        return;
    }
    if let Some(par) = referencia(ls, Some(i)) {
        let (a, b) = if i < par {
            let (x, y) = ls.split_at_mut(par);
            (&mut x[i], &y[0])
        } else {
            let (x, y) = ls.split_at_mut(i);
            (&mut y[0], &x[par])
        };
        a.rotador_mut().sincronizar_con(b.rotador(), true, t);
    }
    ls[i].fijar_desfasado(false);
}

/// `sigue` global: realinea los lienzos desfasados que ya no tienen pausa propia.
fn sigue_global<L: Sinc>(ls: &mut [L], t: f64) {
    for i in 0..ls.len() {
        if ls[i].desfasado() && !ls[i].pausado() {
            reanudar_lienzo(ls, false, i, t);
        }
    }
}

/// Tras `monitores`/`tamano`: el lienzo `i` pierde región visible y pausa propia.
fn restablecer_lienzo<L: Sinc>(ls: &mut [L], global: bool, i: usize, t: f64) {
    let Some(l) = ls.get_mut(i) else {
        return;
    };
    l.rotador_mut().fijar_visible(None);
    if l.pausado() {
        l.fijar_pausado(false);
        reanudar_lienzo(ls, global, i, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lienzo sin ventana para probar la sincronía.
    struct Falso {
        rot: Rotador,
        pausado: bool,
        desfasado: bool,
    }

    impl Sinc for Falso {
        fn rotador(&self) -> &Rotador {
            &self.rot
        }
        fn rotador_mut(&mut self) -> &mut Rotador {
            &mut self.rot
        }
        fn pausado(&self) -> bool {
            self.pausado
        }
        fn fijar_pausado(&mut self, p: bool) {
            self.pausado = p;
        }
        fn desfasado(&self) -> bool {
            self.desfasado
        }
        fn fijar_desfasado(&mut self, d: bool) {
            self.desfasado = d;
        }
    }

    fn par() -> (tempfile::TempDir, Vec<Falso>) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("a.toml"),
            "nombre = \"A\"\nfondo = \"#102030\"\n",
        )
        .unwrap();
        std::fs::write(
            d.path().join("b.toml"),
            "nombre = \"B\"\nfondo = \"#403020\"\n",
        )
        .unwrap();
        let cfg = Config {
            carpeta: d.path().to_path_buf(),
            rotar_cada: 1,
            fps_max: 10,
            ..Config::default()
        };
        let ls = (0..2)
            .map(|_| Falso {
                rot: Rotador::new(d.path(), &cfg, 64, 48, 0.0, 9),
                pausado: false,
                desfasado: false,
            })
            .collect();
        (d, ls)
    }

    #[test]
    fn restablecer_reanuda_y_resincroniza() {
        let (_d, mut ls) = par();
        for l in &mut ls {
            l.rot.tick(0.0);
        }
        // El lienzo 0 queda en pausa propia mientras el 1 rota (2 -> 1 monitores en la extensión).
        ls[0].pausado = true;
        for t in [60.0, 61.0, 62.0] {
            ls[1].rot.tick(t);
        }
        assert_ne!(ls[0].rot.firma_escena(), ls[1].rot.firma_escena());
        restablecer_lienzo(&mut ls, false, 0, 62.0);
        assert!(!ls[0].pausado);
        ls[0].rot.tick(62.0);
        assert_eq!(ls[0].rot.firma_escena(), ls[1].rot.firma_escena());
    }

    #[test]
    fn pausa_propia_global_y_sigue_realinean() {
        let (_d, mut ls) = par();
        for l in &mut ls {
            l.rot.tick(0.0);
        }
        // `pausa 1`; el 0 rota; `pausa` global; `sigue 1`; `sigue`.
        ls[1].pausado = true;
        for t in [60.0, 61.0, 62.0] {
            ls[0].rot.tick(t);
        }
        ls[1].pausado = false;
        reanudar_lienzo(&mut ls, true, 1, 70.0);
        assert!(ls[1].desfasado);
        assert_ne!(ls[0].rot.firma_escena(), ls[1].rot.firma_escena());
        sigue_global(&mut ls, 80.0);
        assert!(!ls[1].desfasado);
        ls[1].rot.tick(80.0);
        assert_eq!(ls[0].rot.firma_escena(), ls[1].rot.firma_escena());
        // Acabado el fundido, ambos comparten calendario de rotación.
        ls[1].rot.tick(82.0);
        assert_eq!(ls[0].rot.proximo_tick(82.0), ls[1].rot.proximo_tick(82.0));
    }

    #[test]
    fn referencia_evita_lienzos_en_pausa() {
        let (_d, mut ls) = par();
        assert_eq!(referencia(&ls, None), Some(0));
        ls[0].pausado = true;
        assert_eq!(referencia(&ls, None), Some(1));
        assert_eq!(referencia(&ls, Some(1)), None);
    }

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
    fn titulos_distinguibles() {
        assert_eq!(titulo_ventana(0), "lumen-renderer");
        assert_eq!(titulo_ventana(1), "lumen-renderer-1");
        assert_eq!(titulo_ventana(7), "lumen-renderer-7");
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
