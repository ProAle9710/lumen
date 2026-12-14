//! Pausa automática en Windows: un hilo evalúa cada segundo si el fondo debe
//! pausarse y avisa al bucle solo cuando el resultado cambia.

use crate::control::Orden;
use crate::monitores::{monitores_tapados, RectV, VentanaV};
use crate::plataforma;
use lumen_core::Config;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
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
    /// HWND de la ventana de cada lienzo (0 = aún sin crear).
    ventanas: Mutex<Vec<isize>>,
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
            ventanas: Mutex::new(Vec::new()),
            despertar: Mutex::new(tx),
        });
        est.aplicar(cfg);
        let hilo = est.clone();
        std::thread::spawn(move || {
            let mut ultimo = false;
            let mut mons = plataforma::monitores();
            // Última pausa propia enviada a cada lienzo.
            let mut ultimas: Vec<bool> = vec![false; mons.len()];
            loop {
                // Monitores conectados/desconectados o con otra resolución/disposición.
                let ahora = plataforma::monitores();
                if !ahora.is_empty() && ahora != mons {
                    mons = ahora.clone();
                    // `restablecer` quita la pausa propia de todos los lienzos conservados:
                    // se olvida lo enviado para reenviar `PausaEn` de los tapados.
                    reiniciar_ultimas(&mut ultimas, mons.len());
                    if !enviar(Orden::MonitoresRects(ahora)) {
                        return;
                    }
                }
                // Explorer reiniciado: el padre murió y arrastró a nuestras ventanas.
                let perdida = hilo.ventanas.lock().is_ok_and(|v| {
                    // SAFETY: IsWindow acepta cualquier valor de HWND.
                    v.iter()
                        .any(|&h| h != 0 && unsafe { IsWindow(h as HWND) } == 0)
                });
                if perdida && !enviar(Orden::VentanaPerdida) {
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
                let tapados =
                    monitores_tapados(&mons, &ventanas_visibles(), hilo.maximizada.load(Relaxed));
                for (i, (&t, u)) in tapados.iter().zip(ultimas.iter_mut()).enumerate() {
                    if t != *u {
                        *u = t;
                        let o = if t {
                            Orden::PausaEn(i)
                        } else {
                            Orden::SigueEn(i)
                        };
                        if !enviar(o) {
                            return;
                        }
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

    /// Registra el HWND de la ventana del lienzo `i` (0 = sin ventana).
    pub fn fijar_ventana(&self, i: usize, hwnd: isize) {
        if let Ok(mut v) = self.ventanas.lock() {
            if v.len() <= i {
                v.resize(i + 1, 0);
            }
            v[i] = hwnd;
        }
    }

    fn decidir(&self) -> bool {
        self.manual.load(Relaxed)
            || (self.ahorro.load(Relaxed) && ahorro_activo())
            || sesion_bloqueada()
            || self.por_ventana_activa()
    }

    /// Pausa global por ventanas: juego/presentación y `pausar_con_foco`, que por
    /// definición dependen del primer plano. Las ventanas que tapan un monitor
    /// pausan solo ese lienzo (ver `monitores_tapados`).
    fn por_ventana_activa(&self) -> bool {
        // SAFETY: sin precondiciones.
        juego_o_presentacion()
            || (self.foco.load(Relaxed) && es_aplicacion(unsafe { GetForegroundWindow() }))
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
fn es_aplicacion(h: HWND) -> bool {
    if h.is_null() {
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

unsafe extern "system" fn recoger(h: HWND, l: LPARAM) -> BOOL {
    // SAFETY: `l` es el `&mut Vec<VentanaV>` que pasa `ventanas_visibles` y vive toda
    // la enumeración (síncrona).
    let v = unsafe { &mut *(l as *mut Vec<VentanaV>) };
    if !es_aplicacion(h) {
        return 1;
    }
    // SAFETY: RECT es un struct de enteros; cero es válido.
    let mut r: RECT = unsafe { std::mem::zeroed() };
    // SAFETY: HWND solo consultado; `r` es local.
    if unsafe { GetWindowRect(h, &mut r) } != 0 {
        v.push(VentanaV {
            rect: RectV::desde_bordes(r.left, r.top, r.right, r.bottom),
            // SAFETY: sin precondiciones.
            maximizada: unsafe { IsZoomed(h) } != 0,
        });
    }
    1
}

/// Ventanas de aplicación visibles con su rectángulo (tengan o no el foco: un
/// vídeo o juego a pantalla completa sin foco también tapa el fondo).
fn ventanas_visibles() -> Vec<VentanaV> {
    let mut v: Vec<VentanaV> = Vec::new();
    // SAFETY: `v` vive hasta que EnumWindows (síncrono) termina.
    unsafe { EnumWindows(Some(recoger), &mut v as *mut Vec<VentanaV> as LPARAM) };
    v
}

/// Tras cambiar la lista de monitores: olvida la pausa propia enviada y ajusta la longitud.
fn reiniciar_ultimas(ultimas: &mut Vec<bool>, n: usize) {
    ultimas.fill(false);
    ultimas.resize(n, false);
}

#[cfg(test)]
mod tests_ultimas {
    use super::reiniciar_ultimas;

    #[test]
    fn cambio_de_monitores_olvida_pausas_enviadas() {
        let mut u = vec![true, false];
        reiniciar_ultimas(&mut u, 3);
        assert_eq!(u, vec![false; 3]);
        reiniciar_ultimas(&mut u, 1);
        assert_eq!(u, vec![false]);
    }
}
