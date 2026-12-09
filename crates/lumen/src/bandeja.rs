//! Icono de bandeja de Windows con su menú (crate `tray-icon`). Se crea en el
//! hilo del bucle de winit, que ya bombea los mensajes Win32 que necesita.

use lumen_core::Config;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const ICONO: &[u8] = include_bytes!("../assets/lumen-32.png");
const FPS: [u32; 4] = [5, 10, 15, 30];
/// Minutos; 0 = nunca.
const ROTAR: [u32; 4] = [0, 5, 10, 30];

#[derive(Debug, PartialEq, Eq)]
pub enum Accion {
    Siguiente,
    Pausa,
    Carpeta,
    Fps(u32),
    Rotar(u32),
    Ahorro,
    Abrir,
    Salir,
}

/// Identificador de menú -> acción.
pub fn accion(id: &str) -> Option<Accion> {
    Some(match id {
        "siguiente" => Accion::Siguiente,
        "pausa" => Accion::Pausa,
        "carpeta" => Accion::Carpeta,
        "ahorro" => Accion::Ahorro,
        "abrir" => Accion::Abrir,
        "salir" => Accion::Salir,
        _ => {
            if let Some(n) = id.strip_prefix("fps") {
                Accion::Fps(n.parse().ok()?)
            } else {
                Accion::Rotar(id.strip_prefix("rotar")?.parse().ok()?)
            }
        }
    })
}

pub struct Bandeja {
    _icono: TrayIcon,
    pausa: CheckMenuItem,
    ahorro: CheckMenuItem,
    fps: Vec<(u32, CheckMenuItem)>,
    rotar: Vec<(u32, CheckMenuItem)>,
}

fn icono() -> Result<Icon, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(ICONO));
    dec.set_transformations(png::Transformations::STRIP_16 | png::Transformations::EXPAND);
    let mut lector = dec.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![
        0;
        lector
            .output_buffer_size()
            .ok_or("icono demasiado grande")?
    ];
    let info = lector.next_frame(&mut buf).map_err(|e| e.to_string())?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("el icono debe ser RGBA de 8 bits".into());
    }
    buf.truncate(info.buffer_size());
    Icon::from_rgba(buf, info.width, info.height).map_err(|e| e.to_string())
}

fn texto_rotar(min: u32) -> String {
    if min == 0 {
        "Nunca".into()
    } else {
        format!("{min} min")
    }
}

impl Bandeja {
    /// `enviar` recibe el id de cada elemento de menú pulsado (desde otro hilo).
    pub fn new(
        cfg: &Config,
        enviar: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<Bandeja, String> {
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| enviar(e.id.0)));
        let e = |r: Result<(), tray_icon::menu::Error>| r.map_err(|e| e.to_string());
        let menu = Menu::new();
        let sig = MenuItem::with_id("siguiente", "Siguiente escena", true, None);
        let pausa = CheckMenuItem::with_id("pausa", "Pausado", true, false, None);
        let carpeta = MenuItem::with_id("carpeta", "Elegir carpeta de escenas…", true, None);
        let sub_fps = Submenu::new("Fotogramas por segundo", true);
        let fps: Vec<_> = FPS
            .iter()
            .map(|&n| {
                let it =
                    CheckMenuItem::with_id(format!("fps{n}"), n.to_string(), true, false, None);
                (n, it)
            })
            .collect();
        for (_, it) in &fps {
            e(sub_fps.append(it))?;
        }
        let sub_rot = Submenu::new("Rotar escena cada", true);
        let rotar: Vec<_> = ROTAR
            .iter()
            .map(|&n| {
                let it =
                    CheckMenuItem::with_id(format!("rotar{n}"), texto_rotar(n), true, false, None);
                (n, it)
            })
            .collect();
        for (_, it) in &rotar {
            e(sub_rot.append(it))?;
        }
        let ahorro =
            CheckMenuItem::with_id("ahorro", "Pausar en ahorro de batería", true, false, None);
        let abrir = MenuItem::with_id("abrir", "Abrir carpeta de escenas", true, None);
        let salir = MenuItem::with_id("salir", "Salir", true, None);
        e(menu.append_items(&[
            &sig,
            &pausa,
            &carpeta,
            &sub_fps,
            &sub_rot,
            &ahorro,
            &abrir,
            &PredefinedMenuItem::separator(),
            &salir,
        ]))?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Lumen")
            .with_icon(icono()?)
            .build()
            .map_err(|e| e.to_string())?;
        let b = Bandeja {
            _icono: tray,
            pausa,
            ahorro,
            fps,
            rotar,
        };
        b.actualizar(cfg, false);
        Ok(b)
    }

    /// Refleja la config y la pausa manual en las marcas del menú.
    pub fn actualizar(&self, cfg: &Config, pausa_manual: bool) {
        self.pausa.set_checked(pausa_manual);
        self.ahorro.set_checked(cfg.pausar_ahorro);
        for (n, it) in &self.fps {
            it.set_checked(*n == cfg.fps_max);
        }
        for (n, it) in &self.rotar {
            it.set_checked(*n == cfg.rotar_cada);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_de_menu() {
        assert_eq!(accion("fps15"), Some(Accion::Fps(15)));
        assert_eq!(accion("rotar0"), Some(Accion::Rotar(0)));
        assert_eq!(accion("salir"), Some(Accion::Salir));
        assert_eq!(accion("nada"), None);
    }
}
