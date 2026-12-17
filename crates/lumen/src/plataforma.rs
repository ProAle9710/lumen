//! Específico de Windows: ventana detrás de los iconos (técnica WorkerW),
//! instancia única y restauración del fondo.

use crate::monitores::{self, RectV};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT,
    MAX_PATH, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MapWindowPoints, HDC, HMONITOR, MONITORINFO,
};
use windows_sys::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnumWindows, FindWindowExW, FindWindowW, GetParent,
    GetWindowLongPtrW, IsWindow, PostMessageW, RegisterClassExW, SendMessageTimeoutW, SetParent,
    SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, CW_USEDEFAULT, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOP, SMTO_NORMAL, SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNORMAL, WM_APP, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
    WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// `MONITORINFO::dwFlags`: monitor principal (no la exporta windows-sys).
const MONITORINFOF_PRIMARY: u32 = 1;

fn ancho(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Mutex con nombre vivo mientras exista el valor.
pub struct Instancia(HANDLE);

impl Drop for Instancia {
    fn drop(&mut self) {
        // SAFETY: handle propio y válido.
        unsafe { CloseHandle(self.0) };
    }
}

pub fn instancia_unica() -> Result<Instancia, String> {
    let nombre = ancho("Local\\LumenWallpaper");
    // SAFETY: `nombre` termina en NUL; atributos nulos.
    let h = unsafe { CreateMutexW(null(), 0, nombre.as_ptr()) };
    if h.is_null() {
        return Err("no se pudo crear el mutex de instancia única".into());
    }
    // SAFETY: lectura del último error del hilo, justo tras CreateMutexW.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: handle propio.
        unsafe { CloseHandle(h) };
        return Err("ya hay una instancia en ejecución".into());
    }
    Ok(Instancia(h))
}

unsafe extern "system" fn buscar_defview(h: HWND, lp: LPARAM) -> i32 {
    let defview = ancho("SHELLDLL_DefView");
    let worker = ancho("WorkerW");
    // SAFETY: cadenas con NUL; `lp` es un `*mut HWND` válido (ver `buscar_workerw`).
    unsafe {
        if !FindWindowExW(h, null_mut(), defview.as_ptr(), null()).is_null() {
            // El WorkerW destino es el siguiente hermano top-level.
            let w = FindWindowExW(null_mut(), h, worker.as_ptr(), null());
            *(lp as *mut HWND) = w;
            return 0; // parar
        }
    }
    1
}

/// Devuelve el WorkerW que hospeda el fondo, o `None` si el shell aún no está listo
/// (sin Progman, sin DefView o sin WorkerW válido).
fn buscar_padre() -> Option<HWND> {
    let progman_c = ancho("Progman");
    let defview = ancho("SHELLDLL_DefView");
    let worker = ancho("WorkerW");
    // SAFETY: llamadas Win32 con cadenas terminadas en NUL y punteros locales válidos.
    unsafe {
        let progman = FindWindowW(progman_c.as_ptr(), null());
        if progman.is_null() {
            return None;
        }
        // Pide a Progman que cree el WorkerW (con y sin parámetros, según versión).
        let mut r = 0usize;
        SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, SMTO_NORMAL, 1000, &mut r);
        SendMessageTimeoutW(progman, 0x052C, 0, 0, SMTO_NORMAL, 1000, &mut r);

        // Win11 24H2+: DefView es hijo de Progman y el WorkerW también.
        let w = if !FindWindowExW(progman, null_mut(), defview.as_ptr(), null()).is_null() {
            FindWindowExW(progman, null_mut(), worker.as_ptr(), null())
        } else {
            // Clásico: WorkerW hermano de la ventana que contiene DefView
            // (si no hay DefView, `w` queda nulo).
            let mut w: HWND = null_mut();
            EnumWindows(Some(buscar_defview), &mut w as *mut HWND as LPARAM);
            w
        };
        (!w.is_null() && IsWindow(w) != 0).then_some(w)
    }
}

pub fn hwnd_de(v: &Window) -> Option<HWND> {
    match v.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

/// ¿Sigue existiendo el HWND de la ventana?
pub fn ventana_viva(v: &Window) -> bool {
    // SAFETY: IsWindow acepta cualquier HWND.
    hwnd_de(v).is_some_and(|h| unsafe { IsWindow(h) } != 0)
}

unsafe extern "system" fn recoger_monitor(
    m: HMONITOR,
    _hdc: HDC,
    _r: *mut RECT,
    lp: LPARAM,
) -> BOOL {
    // SAFETY: `lp` es el `&mut Vec<(RectV, bool)>` que pasa `monitores` y vive toda
    // la enumeración (síncrona); `mi` se inicializa con `cbSize`.
    unsafe {
        let v = &mut *(lp as *mut Vec<(RectV, bool)>);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) != 0 {
            let r = mi.rcMonitor;
            v.push((
                RectV::desde_bordes(r.left, r.top, r.right, r.bottom),
                mi.dwFlags & MONITORINFOF_PRIMARY != 0,
            ));
        }
    }
    1
}

/// Monitores en coordenadas de pantalla virtual (píxeles físicos: el proceso es
/// DPI-aware per-monitor v2, ver `ventana::ejecutar`), el principal primero y el
/// resto por (x, y). Vacío si la enumeración falla. Debe llamarse con el proceso
/// ya DPI-aware (tras crear el bucle de winit); si no, Windows virtualiza los rects.
pub fn monitores() -> Vec<RectV> {
    let mut v: Vec<(RectV, bool)> = Vec::new();
    // SAFETY: HDC y recorte nulos = todos los monitores; `v` vive hasta que la
    // enumeración (síncrona) termina.
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(recoger_monitor),
            &mut v as *mut Vec<(RectV, bool)> as LPARAM,
        );
    }
    let mut m = monitores::ordenar(v);
    m.truncate(crate::ventana::MAX_LIENZOS);
    m
}

/// Coloca la ventana hija sobre el rect `r` (coordenadas de pantalla virtual).
fn posicionar(hwnd: HWND, padre: HWND, r: &RectV, flags: u32) {
    // Imagen del (0,0) de pantalla en el cliente del padre; el rect virtual (que
    // puede tener x/y negativos) se traslada con ella.
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: `hwnd` y `padre` son ventanas vivas; `p` es local.
    unsafe {
        MapWindowPoints(null_mut(), padre, &mut p, 1);
    }
    let (x, y) = monitores::a_coords_padre(r, (p.x, p.y));
    let (w, h) = r.tamano();
    // SAFETY: `hwnd` es una ventana viva.
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOP,
            x,
            y,
            w as i32,
            h as i32,
            SWP_NOACTIVATE | flags,
        );
    }
}

/// Convierte la ventana (oculta) en hija del WorkerW, la muestra y cubre el
/// monitor `r`. `false` si el shell aún no está listo o algo falló: el
/// llamador reintenta y la ventana sigue oculta.
pub fn enganchar(v: &Window, r: &RectV) -> bool {
    let Some(hwnd) = hwnd_de(v) else {
        eprintln!("lumen: no se pudo obtener el HWND de la ventana");
        return false;
    };
    let Some(padre) = buscar_padre() else {
        return false;
    };
    // SAFETY: `hwnd` es nuestra ventana y `padre` una ventana viva del shell.
    unsafe {
        let estilo = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let quitar = WS_POPUP
            | WS_CAPTION
            | WS_THICKFRAME
            | WS_SYSMENU
            | WS_MINIMIZEBOX
            | WS_MAXIMIZEBOX
            | WS_BORDER;
        // WS_CHILD (sin WS_POPUP) ANTES de SetParent.
        SetWindowLongPtrW(hwnd, GWL_STYLE, ((estilo & !quitar) | WS_CHILD) as isize);
        // Sin LAYERED/TRANSPARENT: una hija layered no se pinta con GDI.
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let ex = (ex & !(WS_EX_APPWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT))
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
        SetLastError(0);
        let previo = SetParent(hwnd, padre);
        // El previo de una top-level puede ser nulo sin error: se verifica el padre.
        if GetParent(hwnd) != padre {
            eprintln!(
                "lumen: SetParent falló (previo {previo:?}, error {})",
                GetLastError()
            );
            SetWindowLongPtrW(hwnd, GWL_STYLE, estilo as isize);
            return false;
        }
    }
    posicionar(hwnd, padre, r, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
    true
}

/// Recoloca la ventana ya enganchada sobre el rect `r` (cambio de resolución o
/// de disposición de monitores).
pub fn reposicionar(v: &Window, r: &RectV) {
    let Some(hwnd) = hwnd_de(v) else { return };
    // SAFETY: HWND propio.
    let padre = unsafe { GetParent(hwnd) };
    if !padre.is_null() {
        posicionar(hwnd, padre, r, 0);
    }
}

/// Abre la carpeta en el Explorador.
pub fn abrir_carpeta(ruta: &Path) {
    let (op, carpeta) = (ancho("open"), ancho(&ruta.to_string_lossy()));
    // SAFETY: cadenas terminadas en NUL; el resto de punteros son nulos.
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            carpeta.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (r as usize) <= 32 {
        eprintln!(
            "lumen: no se pudo abrir {} (código {})",
            ruta.display(),
            r as usize
        );
    }
}

/// Vuelve a aplicar el fondo de escritorio actual para que Windows lo repinte.
pub fn restaurar_fondo() {
    let mut ruta = [0u16; MAX_PATH as usize];
    // SAFETY: búfer local de MAX_PATH elementos, que es lo que se declara.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            ruta.len() as u32,
            ruta.as_mut_ptr().cast(),
            0,
        ) == 0
        {
            eprintln!("lumen: no se pudo leer el fondo actual; no se restaura");
            return;
        }
        // La ruta leída termina en NUL; se reaplica sin difundir ni persistir cambios.
        if SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, ruta.as_mut_ptr().cast(), 0) == 0 {
            eprintln!(
                "lumen: no se pudo reaplicar el fondo (error {})",
                GetLastError()
            );
        }
    }
}

/// Redirige stderr a `%LOCALAPPDATA%\Lumen\lumen.log` (con `windows_subsystem` no
/// hay consola) y registra los pánicos ahí.
pub fn iniciar_registro() {
    use std::os::windows::io::IntoRawHandle;
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let dir = Path::new(&base).join("Lumen");
    let _ = std::fs::create_dir_all(&dir);
    let ruta = dir.join("lumen.log");
    let grande = std::fs::metadata(&ruta).is_ok_and(|m| m.len() > 1_000_000);
    let f = if grande {
        std::fs::File::create(&ruta)
    } else {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&ruta)
    };
    if let Ok(f) = f {
        // std lee el handle de stderr en cada escritura; el archivo vive hasta salir.
        // SAFETY: el handle es válido y se cede al proceso (no se cierra).
        unsafe { SetStdHandle(STD_ERROR_HANDLE, f.into_raw_handle() as HANDLE) };
    }
    std::panic::set_hook(Box::new(|info| eprintln!("lumen: PÁNICO: {info}")));
}

type Cierre = Box<dyn Fn(Mensaje) + Send + 'static>;
static CIERRE: OnceLock<Mutex<Cierre>> = OnceLock::new();

/// Mensaje que `lumen.exe siguiente` (menú del escritorio) envía a la instancia en marcha.
const WM_SIGUIENTE: u32 = WM_APP + 1;
const CLASE_CIERRE: &str = "LumenCierre";

/// Lo que la ventana oculta pide al bucle.
pub enum Mensaje {
    Salir,
    Siguiente,
}

unsafe extern "system" fn proc_cierre(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let avisar = |m: Mensaje| {
        if let Some(c) = CIERRE.get().and_then(|c| c.lock().ok()) {
            c(m);
        }
    };
    let pedir_salida = || avisar(Mensaje::Salir);
    match msg {
        WM_SIGUIENTE => {
            avisar(Mensaje::Siguiente);
            0
        }
        WM_CLOSE => {
            pedir_salida();
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wp != 0 {
                pedir_salida();
            }
            0
        }
        // SAFETY: reenvío de los mismos argumentos recibidos.
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

/// Ventana top-level oculta "Lumen" que recibe WM_CLOSE / fin de sesión (p. ej.
/// desde el instalador) y `WM_SIGUIENTE`, y se los pasa a `avisar`. Debe crearse
/// en el hilo del bucle.
pub fn ventana_cierre(avisar: impl Fn(Mensaje) + Send + 'static) {
    if CIERRE.set(Mutex::new(Box::new(avisar))).is_err() {
        return;
    }
    let clase = ancho(CLASE_CIERRE);
    let titulo = ancho("Lumen");
    // SAFETY: estructura inicializada con cbSize; cadenas con NUL; procedimiento válido.
    unsafe {
        let inst = GetModuleHandleW(null());
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(proc_cierre);
        wc.hInstance = inst;
        wc.lpszClassName = clase.as_ptr();
        if RegisterClassExW(&wc) == 0 {
            eprintln!(
                "lumen: no se pudo registrar la clase de cierre ({})",
                GetLastError()
            );
            return;
        }
        let h = CreateWindowExW(
            0,
            clase.as_ptr(),
            titulo.as_ptr(),
            WS_OVERLAPPED,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if h.is_null() {
            eprintln!(
                "lumen: no se pudo crear la ventana de cierre ({})",
                GetLastError()
            );
        }
    }
}

/// `lumen.exe siguiente`: pide la siguiente escena a la instancia en marcha.
pub fn pedir_siguiente() -> Result<(), String> {
    let clase = ancho(CLASE_CIERRE);
    // SAFETY: cadena con NUL; PostMessageW acepta cualquier HWND y no bloquea.
    unsafe {
        let h = FindWindowW(clase.as_ptr(), null());
        if h.is_null() {
            return Err("Lumen no está en ejecución".into());
        }
        if PostMessageW(h, WM_SIGUIENTE, 0, 0) == 0 {
            return Err(format!("no se pudo avisar a Lumen ({})", GetLastError()));
        }
    }
    Ok(())
}
