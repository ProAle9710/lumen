//! Pausa automática en Windows: un hilo evalúa cada segundo si el fondo debe
//! pausarse y avisa al bucle solo cuando el resultado cambia.

use crate::control::Orden;
use lumen_core::Config;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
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
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, IsZoomed,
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

    fn por_ventana_activa(&self) -> bool {
        if pantalla_completa_o_juego() {
            return true;
        }
        // SAFETY: llamadas Win32 sin precondiciones; HWND solo se compara/consulta.
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null()
                || fg as isize == self.ventana.load(Relaxed)
                || es_escritorio(fg)
                || es_nuestra(fg)
                || IsWindowVisible(fg) == 0
                || IsIconic(fg) != 0
            {
                return false;
            }
            if self.foco.load(Relaxed) {
                return true;
            }
            self.maximizada.load(Relaxed) && IsZoomed(fg) != 0 && en_monitor_principal(fg)
        }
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

/// Juego/pantalla completa exclusiva/presentación, o ventana en primer plano que
/// cubre por completo el monitor principal.
fn pantalla_completa_o_juego() -> bool {
    let mut q: QUERY_USER_NOTIFICATION_STATE = 0;
    // SAFETY: salida local; llamadas Win32 sin más precondiciones.
    unsafe {
        if SHQueryUserNotificationState(&mut q) >= 0
            && matches!(
                q,
                QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
            )
        {
            return true;
        }
        let fg = GetForegroundWindow();
        if fg.is_null() || es_escritorio(fg) || es_nuestra(fg) || IsIconic(fg) != 0 {
            return false;
        }
        if IsWindowVisible(fg) == 0 || !en_monitor_principal(fg) {
            return false;
        }
        let mut r: RECT = std::mem::zeroed();
        let prin = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        match (GetWindowRect(fg, &mut r) != 0, info_monitor(prin)) {
            (true, Some(m)) => {
                r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
            }
            _ => false,
        }
    }
}
