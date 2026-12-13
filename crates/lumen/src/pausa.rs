//! Pausa automática en Windows: un hilo evalúa cada segundo si el fondo debe
//! pausarse y avisa al bucle solo cuando el resultado cambia.

use crate::control::Orden;
use lumen_core::Config;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_BUSY, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, GWL_EXSTYLE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// Ajustes y estado compartidos entre el bucle y el hilo de pausa.
pub struct Estado {
    manual: AtomicBool,
    ahorro: AtomicBool,
    foco: AtomicBool,
    maximizada: AtomicBool,
    /// HWND de nuestra ventana (0 = aún sin crear).
    ventana: AtomicIsize,
    despertar: Mutex<Sender<()>>,
}

impl Estado {
    /// Arranca el hilo; `enviar` entrega la orden al bucle (`false` = bucle cerrado).
    pub fn iniciar(cfg: &Config, enviar: impl Fn(Orden) -> bool + Send + 'static) -> Arc<Estado> {
        let (tx, rx) = channel::<()>();
        let est = Arc::new(Estado {
            manual: AtomicBool::new(false),
            ahorro: AtomicBool::new(false),
            foco: AtomicBool::new(false),
            maximizada: AtomicBool::new(false),
            ventana: AtomicIsize::new(0),
            despertar: Mutex::new(tx),
        });
        est.aplicar(cfg);
        let hilo = est.clone();
        std::thread::spawn(move || {
            let mut ultimo = false;
            let mut monitor = tamano_principal();
            loop {
                // Cambio de resolución del monitor principal.
                let ahora = tamano_principal();
                if ahora.is_some() && ahora != monitor {
                    monitor = ahora;
                    if let Some((w, h)) = ahora {
                        if !enviar(Orden::Tamano(w, h)) {
                            return;
                        }
                    }
                }
                // Explorer reiniciado: el padre murió y arrastró a nuestra ventana.
                let v = hilo.ventana.load(Relaxed);
                // SAFETY: IsWindow acepta cualquier valor de HWND.
                if v != 0 && unsafe { IsWindow(v as HWND) } == 0 && !enviar(Orden::VentanaPerdida) {
                    return;
                }
                let pausar = hilo.decidir();
                if pausar != ultimo {
                    ultimo = pausar;
                    let o = if pausar { Orden::Pausa } else { Orden::Sigue };
                    if !enviar(o) {
                        return;
                    }
                }
                if let Err(RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_secs(1))
                {
                    return;
                }
            }
        });
        est
    }

    fn despertar(&self) {
        if let Ok(tx) = self.despertar.lock() {
            let _ = tx.send(());
        }
    }

    /// Copia los ajustes de la config (al arrancar y en cada recarga).
    pub fn aplicar(&self, cfg: &Config) {
        self.ahorro.store(cfg.pausar_ahorro, Relaxed);
        self.foco.store(cfg.pausar_con_foco, Relaxed);
        self.maximizada.store(cfg.pausar_maximizada, Relaxed);
        self.despertar();
    }

    /// Pausa manual desde la bandeja (prevalece sobre todo lo demás).
    pub fn fijar_manual(&self, pausa: bool) {
        self.manual.store(pausa, Relaxed);
        self.despertar();
    }

    pub fn fijar_ventana(&self, hwnd: isize) {
        self.ventana.store(hwnd, Relaxed);
    }

    fn decidir(&self) -> bool {
        self.manual.load(Relaxed)
            || (self.ahorro.load(Relaxed) && ahorro_activo())
            || sesion_bloqueada()
            || self.por_ventana_activa()
    }

    /// Pausa por ventanas: mira todas las ventanas visibles, no solo la que
    /// tiene el foco (un vídeo o juego a pantalla completa sin foco también tapa
    /// el fondo). `pausar_con_foco` sí depende, por definición, del primer plano.
    fn por_ventana_activa(&self) -> bool {
        if juego_o_presentacion() {
            return true;
        }
        let propia = self.ventana.load(Relaxed);
        if alguna_tapa(propia, self.maximizada.load(Relaxed)) {
            return true;
        }
        // SAFETY: sin precondiciones.
        self.foco.load(Relaxed) && es_aplicacion(unsafe { GetForegroundWindow() }, propia)
    }
}

fn ahorro_activo() -> bool {
    // SAFETY: estructura local de salida.
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        GetSystemPowerStatus(&mut s) != 0 && s.SystemStatusFlag == 1
    }
}

/// Pantalla bloqueada o escritorio seguro: el escritorio de entrada no es accesible.
fn sesion_bloqueada() -> bool {
    // SAFETY: sin precondiciones; el handle se cierra enseguida.
    unsafe {
        // DESKTOP_SWITCHDESKTOP
        let d = OpenInputDesktop(0, 0, 0x0100);
        if d.is_null() {
            return true;
        }
        CloseDesktop(d);
    }
    false
}

fn clase(h: HWND) -> String {
    let mut b = [0u16; 64];
    // SAFETY: búfer local con su longitud.
    let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// El propio escritorio y la barra de tareas no cuentan como ventanas de aplicación.
fn es_escritorio(h: HWND) -> bool {
    matches!(
        clase(h).as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "NotifyIconOverflowWindow"
    )
}

/// Ventanas de este proceso (diálogos, menús de la bandeja).
fn es_nuestra(h: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` es un puntero local válido.
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    // SAFETY: sin precondiciones.
    pid == unsafe { GetCurrentProcessId() }
}

fn info_monitor(m: *mut core::ffi::c_void) -> Option<RECT> {
    // SAFETY: `cbSize` inicializado; estructura local de salida.
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        (!m.is_null() && GetMonitorInfoW(m, &mut mi) != 0).then_some(mi.rcMonitor)
    }
}

/// Ancho y alto del monitor principal.
fn tamano_principal() -> Option<(u32, u32)> {
    // SAFETY: sin precondiciones.
    let p = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let r = info_monitor(p)?;
    Some((
        (r.right - r.left).max(1) as u32,
        (r.bottom - r.top).max(1) as u32,
    ))
}

fn en_monitor_principal(h: HWND) -> bool {
    // SAFETY: sin precondiciones.
    unsafe {
        let p = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        !p.is_null() && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == p
    }
}

/// Juego D3D a pantalla completa exclusiva, presentación o modo «ocupado».
fn juego_o_presentacion() -> bool {
    let mut q: QUERY_USER_NOTIFICATION_STATE = 0;
    // SAFETY: salida local.
    let ok = unsafe { SHQueryUserNotificationState(&mut q) } >= 0;
    ok && matches!(
        q,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
    )
}

/// Ventana de aplicación que se ve: visible, sin minimizar, en el escritorio
/// virtual actual (no «cloaked»), que no es el escritorio/barra ni nuestra, y
/// que no es una capa transparente o de herramientas (overlays de GPU, etc.).
fn es_aplicacion(h: HWND, propia: isize) -> bool {
    if h.is_null() || h as isize == propia {
        return false;
    }
    // SAFETY: llamadas Win32 sobre un HWND que solo se consulta; salidas locales.
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        ) >= 0
            && cloaked != 0
        {
            return false;
        }
    }
    !es_escritorio(h) && !es_nuestra(h)
}

struct Busqueda {
    propia: isize,
    maximizada: bool,
    monitor: RECT,
    tapa: bool,
}

unsafe extern "system" fn revisar(h: HWND, l: LPARAM) -> BOOL {
    // SAFETY: `l` es el `&mut Busqueda` que pasa `alguna_tapa` y vive toda la enumeración.
    let b = unsafe { &mut *(l as *mut Busqueda) };
    if !es_aplicacion(h, b.propia) {
        return 1;
    }
    let mut r: RECT = unsafe { std::mem::zeroed() };
    // SAFETY: salida local.
    let cubre = unsafe { GetWindowRect(h, &mut r) } != 0
        && r.left <= b.monitor.left
        && r.top <= b.monitor.top
        && r.right >= b.monitor.right
        && r.bottom >= b.monitor.bottom;
    // SAFETY: sin precondiciones.
    let maxim = b.maximizada && unsafe { IsZoomed(h) } != 0 && en_monitor_principal(h);
    if cubre || maxim {
        b.tapa = true;
        return 0; // basta con una: parar la enumeración
    }
    1
}

/// ¿Alguna ventana (tenga o no el foco) cubre por completo el monitor principal
/// o, con `maximizada`, está maximizada en él?
fn alguna_tapa(propia: isize, maximizada: bool) -> bool {
    // SAFETY: sin precondiciones.
    let prin = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let Some(monitor) = info_monitor(prin) else {
        return false;
    };
    let mut b = Busqueda {
        propia,
        maximizada,
        monitor,
        tapa: false,
    };
    // SAFETY: `b` vive hasta que EnumWindows (síncrono) termina.
    unsafe { EnumWindows(Some(revisar), &mut b as *mut Busqueda as LPARAM) };
    b.tapa
}
