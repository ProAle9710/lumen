use crate::config::{Config, Orden};
use crate::escena::Escena;
use crate::geom::Rect;
use crate::motor::Motor;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

/// Duración del fundido entre escenas (spec §7.4).
pub const FUNDIDO_S: f64 = 1.5;

/// Fundido en curso. Solo se guarda el marco saliente congelado (`buf`); el
/// entrante es el del motor actual. La mezcla exacta `sal·(1-a) + ent·a` se
/// calcula al presentar (ver `mezclar_canal`), sin tercer búfer. `redimensionar`
/// corta el fundido (los búferes cambian de tamaño).
struct Fundido {
    inicio: f64,
    a: f32,
    ultimo: f64,
    buf: Pixmap,
}

/// Mezcla un canal: `sal·(1-a) + ent·a` redondeado.
#[inline]
pub fn mezclar_canal(sal: u8, ent: u8, a: f32) -> u8 {
    (sal as f32 + (ent as f32 - sal as f32) * a).round() as u8
}

/// Escribe en `out` la mezcla de dos marcos RGBA (para tests y herramientas;
/// `ventana.rs` mezcla al convertir a su búfer).
pub fn mezclar_marcos(saliente: &[u8], entrante: &[u8], a: f32, out: &mut [u8]) {
    for ((o, s), e) in out.iter_mut().zip(saliente).zip(entrante) {
        *o = mezclar_canal(*s, *e, a);
    }
}

pub struct Rotador {
    carpeta: PathBuf,
    fps_max: u32,
    rotar_cada: u32,
    orden: Orden,
    primera: String,
    ancho: u32,
    alto: u32,
    semilla_base: u64,
    cuenta: u64,
    lista: Vec<PathBuf>,
    idx: usize,
    motor: Option<Motor>,
    semilla_actual: u64,
    nombre: Option<String>,
    negro: Option<Pixmap>,
    fundido: Option<Fundido>,
    proxima_rot: Option<f64>,
    completo: bool,
    /// Región visible (coords del búfer) que heredan todas las escenas.
    visible: Option<Vec<Rect>>,
    avisos: Vec<String>,
}

fn mezclar(x: u64) -> u64 {
    // splitmix64
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn listar(carpeta: &Path, avisos: &mut Vec<String>) -> Vec<PathBuf> {
    let leido = match std::fs::read_dir(carpeta) {
        Ok(r) => r,
        Err(e) => {
            avisos.push(format!("no se pudo leer {}: {e}", carpeta.display()));
            return Vec::new();
        }
    };
    let mut v: Vec<PathBuf> = leido
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "toml"))
        .collect();
    v.sort();
    v
}

fn negro(ancho: u32, alto: u32) -> Pixmap {
    let mut p = Pixmap::new(ancho.max(1), alto.max(1)).expect("tamaño de pixmap válido");
    p.fill(tiny_skia::Color::BLACK);
    p
}

impl Rotador {
    pub fn new(
        carpeta: &Path,
        cfg: &Config,
        ancho: u32,
        alto: u32,
        t: f64,
        semilla_base: u64,
    ) -> Rotador {
        let mut r = Rotador {
            carpeta: carpeta.to_path_buf(),
            fps_max: cfg.fps_max.max(1),
            rotar_cada: cfg.rotar_cada,
            orden: cfg.orden,
            primera: cfg.primera.clone(),
            ancho: ancho.max(1),
            alto: alto.max(1),
            semilla_base,
            cuenta: 0,
            lista: Vec::new(),
            idx: 0,
            motor: None,
            semilla_actual: 0,
            nombre: None,
            negro: None,
            fundido: None,
            proxima_rot: None,
            completo: true,
            visible: None,
            avisos: Vec::new(),
        };
        r.recargar_lista(t);
        r
    }

    fn nueva_semilla(&mut self) -> u64 {
        self.cuenta += 1;
        mezclar(self.semilla_base ^ self.cuenta.wrapping_mul(0x2545_F491_4F6C_DD1D)) | 1
    }

    fn programar_rotacion(&mut self, t: f64) {
        self.proxima_rot = (self.rotar_cada > 0).then_some(t + self.rotar_cada as f64 * 60.0);
    }

    fn ordenar(&mut self) {
        self.lista.sort();
        if self.orden == Orden::Aleatorio {
            let mut s = mezclar(self.semilla_base ^ 0xA5A5);
            for i in (1..self.lista.len()).rev() {
                s = mezclar(s);
                self.lista.swap(i, (s % (i as u64 + 1)) as usize);
            }
        }
        // La escena `primera` (si existe) va en la posición 0; el resto conserva su orden.
        if !self.primera.is_empty() {
            let pos = self
                .lista
                .iter()
                .position(|p| p.file_stem().is_some_and(|n| n == self.primera.as_str()));
            if let Some(i) = pos {
                self.lista[..=i].rotate_right(1);
            }
        }
    }

    fn ruta_actual(&self) -> Option<&Path> {
        self.motor
            .as_ref()
            .and_then(|_| self.lista.get(self.idx))
            .map(PathBuf::as_path)
    }

    /// Sustituye el motor por uno nuevo de `esc`. Con `fundir`, congela antes
    /// el marco saliente. El motor viejo se suelta antes de construir el nuevo
    /// para no tener ambos en memoria a la vez.
    fn instalar(&mut self, esc: &Escena, ruta: &Path, semilla: u64, fundir: bool, t: f64) {
        let dir = ruta.parent().map(Path::to_path_buf).unwrap_or_default();
        self.fundido = match (fundir, self.motor.take()) {
            (true, Some(mut m)) => {
                // El saliente se congela entero: sus zonas tapadas no se pintaron y
                // podrían destaparse (y verse) durante el fundido.
                m.fijar_visible(None);
                if m.pendiente_visible() {
                    m.repintar_visible();
                }
                let buf = match self.fundido.take() {
                    // Fundido interrumpido: se parte de lo que se veía, que
                    // se mezcla sobre el propio búfer congelado.
                    Some(mut f) => {
                        for (d, e) in f.buf.data_mut().iter_mut().zip(m.marco().data()) {
                            *d = mezclar_canal(*d, *e, f.a);
                        }
                        f.buf
                    }
                    None => m.marco().clone(),
                };
                Some(Fundido {
                    inicio: t,
                    a: 0.0,
                    ultimo: t - 1.0 / self.fps_max as f64,
                    buf,
                })
            }
            // Recarga sin fundido: un fundido en curso sigue (sin corte).
            _ => self.fundido.take(),
        };
        self.negro = None;
        let mut m = Motor::new(esc, &dir, self.ancho, self.alto, 1.0, self.fps_max, semilla);
        m.forzar_completo();
        // Con fundido en curso el entrante se pinta entero (ver `visible_efectiva`).
        m.fijar_visible(self.visible_efectiva());
        for a in m.avisos() {
            self.avisos.push(format!("{}: {a}", ruta.display()));
        }
        self.motor = Some(m);
        self.semilla_actual = semilla;
        self.nombre = Some(esc.nombre.clone());
        self.completo = true;
    }

    fn poner_negro(&mut self) {
        self.motor = None;
        self.fundido = None;
        self.nombre = None;
        self.proxima_rot = None;
        self.negro = Some(negro(self.ancho, self.alto));
        self.completo = true;
    }

    /// Prueba `lista[desde]`, `desde+1`, ... (cíclico, `intentos` candidatas) y
    /// carga la primera válida. `false` si ninguna lo era (el estado no cambia).
    fn cargar_desde(&mut self, desde: usize, intentos: usize, fundir: bool, t: f64) -> bool {
        let n = self.lista.len();
        for k in 0..intentos.min(n) {
            let i = (desde + k) % n;
            let ruta = self.lista[i].clone();
            match Escena::cargar(&ruta) {
                Ok(esc) => {
                    let semilla = self.nueva_semilla();
                    self.idx = i;
                    self.instalar(&esc, &ruta, semilla, fundir, t);
                    self.programar_rotacion(t);
                    return true;
                }
                Err(e) => self.avisos.push(format!("escena omitida: {e}")),
            }
        }
        false
    }

    pub fn proximo_tick(&self, t: f64) -> Option<f64> {
        if self.completo {
            return Some(t);
        }
        if let Some(f) = &self.fundido {
            return Some((f.ultimo + 1.0 / self.fps_max as f64).max(t));
        }
        let rot = self
            .proxima_rot
            .filter(|_| self.lista.len() > 1)
            .map(|r| r.max(t));
        let motor = self.motor.as_ref().and_then(|m| m.proximo_tick(t));
        match (rot, motor) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn tick(&mut self, t: f64) -> Vec<Rect> {
        if self.fundido.is_none()
            && self.lista.len() > 1
            && self.proxima_rot.is_some_and(|r| r <= t)
        {
            // Rotación automática: si el retraso es pequeño (p. ej. esperó un fundido), la
            // siguiente se cuenta desde el instante previsto para no desfasarse; tras un
            // retraso grande (pausa larga) vale la de `siguiente` (t + per), que no puede
            // caer dentro del fundido.
            let previsto = self.proxima_rot;
            self.siguiente(t);
            if let (Some(p), true) = (previsto, self.rotar_cada > 0) {
                let per = self.rotar_cada as f64 * 60.0;
                if t - p < per.min(2.0 * FUNDIDO_S) {
                    self.proxima_rot = Some(p + per);
                }
            }
        }
        let total = Rect {
            x: 0,
            y: 0,
            w: self.ancho,
            h: self.alto,
        };
        let Some(motor) = self.motor.as_mut() else {
            return if std::mem::take(&mut self.completo) {
                vec![total]
            } else {
                Vec::new()
            };
        };
        let rects = motor.tick(t);
        let Some(f) = self.fundido.as_mut() else {
            if std::mem::take(&mut self.completo) {
                return vec![total];
            }
            return rects;
        };
        self.completo = false;
        let a = ((t - f.inicio) / FUNDIDO_S).clamp(0.0, 1.0);
        f.ultimo = t;
        f.a = a as f32;
        if a >= 1.0 {
            self.fundido = None; // libera el búfer congelado
                                 // Acabado el fundido el motor vuelve a pintar solo la región visible.
            if self.visible.is_some() {
                motor.fijar_visible(self.visible.clone());
            }
        }
        vec![total]
    }

    /// Rect completo del marco actual SIN avanzar la simulación ni rotar (para
    /// repintar en pausa). Solo si el marco nunca se pintó entero (primer cuadro,
    /// tras redimensionar o recargar) pinta con `tick(t)`. Con un fundido en curso
    /// equivale a `tick(t)`.
    pub fn repintar(&mut self, t: f64) -> Vec<Rect> {
        if self.fundido.is_some() {
            return self.tick(t);
        }
        if let Some(m) = self.motor.as_mut() {
            if m.pendiente_completo() {
                m.tick(t);
            } else if m.pendiente_visible() && !self.completo {
                // Zonas recién destapadas: se pintan con el estado congelado
                // (sin avanzar las capas) y solo ellas se presentan.
                self.completo = false;
                return m.repintar_visible();
            }
        }
        if let Some(m) = self.motor.as_mut() {
            // Con repintado completo pendiente, se consume lo pendiente y se
            // presenta el total.
            if m.pendiente_visible() {
                m.repintar_visible();
            }
        }
        self.completo = false;
        vec![self.rect_total()]
    }

    /// Fija la región visible (coords del búfer; `None` = todo). La heredan la
    /// escena actual y las que se creen después. Durante un fundido se pinta
    /// todo y al acabar vuelve a rasterizarse solo lo visible.
    pub fn fijar_visible(&mut self, visible: Option<Vec<Rect>>) {
        self.visible = visible;
        let efectiva = self.visible_efectiva();
        if let Some(m) = self.motor.as_mut() {
            m.fijar_visible(efectiva);
        }
    }

    /// Región que se aplica al motor: durante un fundido, ninguna (todo se
    /// pinta), porque el entrante se mezcla en pantalla completa y una zona
    /// destapada a mitad se vería sin pintar.
    fn visible_efectiva(&self) -> Option<Vec<Rect>> {
        if self.fundido.is_some() {
            None
        } else {
            self.visible.clone()
        }
    }

    /// Marco actual. Durante un fundido es el marco ENTRANTE; el visible es
    /// `mezclar(congelado, marco, a)` según `fundido()`.
    pub fn marco(&self) -> &Pixmap {
        match (&self.motor, &self.negro) {
            (Some(m), _) => m.marco(),
            (None, Some(n)) => n,
            (None, None) => unreachable!("sin motor siempre hay marco negro"),
        }
    }

    /// Fundido en curso: (marco saliente congelado, progreso `a` en 0..1).
    pub fn fundido(&self) -> Option<(&Pixmap, f32)> {
        self.fundido.as_ref().map(|f| (&f.buf, f.a))
    }

    pub fn en_fundido(&self) -> bool {
        self.fundido.is_some()
    }

    /// Fundido a la siguiente escena válida de la lista.
    pub fn siguiente(&mut self, t: f64) {
        let n = self.lista.len();
        if n == 0 {
            return;
        }
        if !self.cargar_desde(self.idx + 1, n - 1, true, t) {
            // Solo hay una (o ninguna otra válida): la actual sigue.
            self.programar_rotacion(t);
        }
    }

    /// La carpeta cambió: relee la lista. Si la escena actual sigue en ella
    /// continúa sin interrupción; si no, se hace fundido a otra. Devuelve
    /// `true` si cargó una escena nueva (o pasó a negro).
    pub fn recargar_lista(&mut self, t: f64) -> bool {
        let previa = self.ruta_actual().map(Path::to_path_buf);
        self.lista = listar(&self.carpeta, &mut self.avisos);
        self.ordenar();
        if self.lista.is_empty() {
            self.avisos.push(format!(
                "no hay escenas *.toml en {}; se muestra negro",
                self.carpeta.display()
            ));
            self.poner_negro();
            return true;
        }
        if let Some(i) = previa.and_then(|p| self.lista.iter().position(|x| *x == p)) {
            self.idx = i;
            return false;
        }
        let fundir = self.motor.is_some();
        if self.cargar_desde(0, self.lista.len(), fundir, t) {
            return true;
        }
        if self.motor.is_none() {
            self.avisos
                .push("ninguna escena válida; se muestra negro".into());
            self.poner_negro();
        }
        self.motor.is_none()
    }

    /// El archivo de la escena actual cambió: recarga en el acto, sin fundido
    /// y con la misma semilla. Si está roto se conserva la versión anterior.
    pub fn recargar_actual(&mut self, t: f64) {
        let Some(ruta) = self.ruta_actual().map(Path::to_path_buf) else {
            return;
        };
        match Escena::cargar(&ruta) {
            Ok(esc) => {
                let s = self.semilla_actual;
                self.instalar(&esc, &ruta, s, false, t);
            }
            Err(e) => self
                .avisos
                .push(format!("recarga omitida, se conserva la anterior: {e}")),
        }
    }

    pub fn aplicar_config(&mut self, cfg: &Config, t: f64) {
        let fps = cfg.fps_max.max(1);
        if fps != self.fps_max {
            self.fps_max = fps;
            if let Some(m) = self.motor.as_mut() {
                m.set_fps_max(fps);
            }
        }
        if cfg.rotar_cada != self.rotar_cada {
            self.rotar_cada = cfg.rotar_cada;
            self.programar_rotacion(t);
        }
        if cfg.orden != self.orden || cfg.primera != self.primera {
            self.orden = cfg.orden;
            self.primera = cfg.primera.clone();
            let actual = self.ruta_actual().map(Path::to_path_buf);
            self.ordenar();
            if let Some(i) = actual.and_then(|p| self.lista.iter().position(|x| *x == p)) {
                self.idx = i;
            }
        }
        if cfg.carpeta != self.carpeta {
            self.carpeta = cfg.carpeta.clone();
            self.recargar_lista(t);
        }
    }

    /// Corta cualquier fundido en curso (los búferes cambian de tamaño).
    pub fn redimensionar(&mut self, ancho: u32, alto: u32) {
        self.ancho = ancho.max(1);
        self.alto = alto.max(1);
        self.fundido = None;
        self.visible = None;
        match self.motor.as_mut() {
            Some(m) => m.redimensionar(self.ancho, self.alto),
            None => self.negro = Some(negro(self.ancho, self.alto)),
        }
        self.completo = true;
    }

    /// Fuerza que el próximo `tick` devuelva la pantalla completa.
    pub fn forzar_completo(&mut self) {
        self.completo = true;
    }

    pub fn rect_total(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.ancho,
            h: self.alto,
        }
    }

    /// Identifica la escena en pantalla: (índice en la lista, semilla).
    pub fn firma_escena(&self) -> Option<(usize, u64)> {
        self.motor.as_ref().map(|_| (self.idx, self.semilla_actual))
    }

    /// Alinea este rotador con `otro` (misma carpeta, config y semilla base):
    /// misma escena, misma semilla, contador de semillas y próxima rotación, para
    /// que a partir de ahí elijan las mismas escenas con los mismos instantes.
    /// Si ya muestran la misma escena solo se copia el reloj de rotación (sin
    /// reiniciar nada). Con `fundir`, la escena distinta entra con el fundido normal
    /// desde el último marco (sin salto visible); sin él, reemplaza al instante
    /// (lienzo recién creado, aún sin nada visible).
    pub fn sincronizar_con(&mut self, otro: &Rotador, fundir: bool, t: f64) {
        if self.firma_escena() != otro.firma_escena() {
            let Some(ruta) = otro.ruta_actual().map(Path::to_path_buf) else {
                return;
            };
            let Some(i) = self.lista.iter().position(|x| *x == ruta) else {
                return;
            };
            let Ok(esc) = Escena::cargar(&ruta) else {
                return;
            };
            if !fundir {
                self.fundido = None;
            }
            self.idx = i;
            self.instalar(&esc, &ruta, otro.semilla_actual, fundir, t);
        }
        self.cuenta = otro.cuenta;
        self.proxima_rot = otro.proxima_rot;
    }

    pub fn escena_actual(&self) -> Option<&str> {
        self.nombre.as_deref()
    }

    /// ¿Alguna de `rutas` es el archivo de la escena actual?
    pub fn usa_archivo(&self, rutas: &[PathBuf]) -> bool {
        self.ruta_actual()
            .and_then(Path::file_name)
            .is_some_and(|n| rutas.iter().any(|r| r.file_name() == Some(n)))
    }

    pub fn avisos(&mut self) -> Vec<String> {
        std::mem::take(&mut self.avisos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const A: &str = "nombre = \"A\"\nfondo = \"#102030\"\n";
    const B: &str =
        "nombre = \"B\"\nfondo = \"#403020\"\n[[capa]]\ntipo = \"estrellas\"\nsemilla = 7\n";

    fn cfg(carpeta: &Path, rotar: u32) -> Config {
        Config {
            carpeta: carpeta.to_path_buf(),
            rotar_cada: rotar,
            fps_max: 10,
            ..Config::default()
        }
    }

    fn dos() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.toml"), A).unwrap();
        fs::write(d.path().join("b.toml"), B).unwrap();
        d
    }

    fn nombres(r: &Rotador) -> Vec<String> {
        r.lista
            .iter()
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn tres(primera: &str, orden: Orden) -> Rotador {
        let d = tempfile::tempdir().unwrap();
        for n in ["a", "ascii-faro", "z"] {
            fs::write(d.path().join(format!("{n}.toml")), A).unwrap();
        }
        let mut c = cfg(d.path(), 0);
        c.primera = primera.to_string();
        c.orden = orden;
        let mut r = Rotador::new(d.path(), &c, 8, 8, 0.0, 42);
        r.ordenar();
        r
    }

    #[test]
    fn primera_coloca_el_faro_el_primero() {
        let r = tres("ascii-faro", Orden::Alfabetico);
        assert_eq!(nombres(&r), ["ascii-faro", "a", "z"]);
        let r = tres("ascii-faro", Orden::Aleatorio);
        assert_eq!(nombres(&r)[0], "ascii-faro");
        assert_eq!(nombres(&r).len(), 3);
    }

    #[test]
    fn primera_inexistente_o_vacia_no_cambia_el_orden() {
        let r = tres("no-existe", Orden::Alfabetico);
        assert_eq!(nombres(&r), ["a", "ascii-faro", "z"]);
        let r = tres("", Orden::Alfabetico);
        assert_eq!(nombres(&r), ["a", "ascii-faro", "z"]);
    }

    fn todo_negro(p: &Pixmap) -> bool {
        p.data().chunks(4).all(|c| c == [0, 0, 0, 255])
    }

    #[test]
    fn mismos_t_y_semilla_eligen_la_misma_escena_y_fundido() {
        let d = dos();
        let c = cfg(d.path(), 1);
        let mut a = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        let mut b = Rotador::new(d.path(), &c, 128, 96, 0.0, 9);
        for t in [0.0, 10.0, 60.0, 60.3, 60.6, 61.0, 120.0, 120.2, 121.0] {
            a.tick(t);
            b.tick(t);
            assert_eq!(a.firma_escena(), b.firma_escena(), "t={t}");
            assert_eq!(a.en_fundido(), b.en_fundido(), "t={t}");
            assert_eq!(a.fundido().map(|f| f.1), b.fundido().map(|f| f.1), "t={t}");
            assert_eq!(a.proximo_tick(t), b.proximo_tick(t), "t={t}");
        }
    }

    #[test]
    fn rotacion_automatica_mantiene_calendario_tras_un_fundido() {
        let d = dos();
        let c = cfg(d.path(), 1);
        let mut a = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        let mut b = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        a.tick(0.0);
        b.tick(0.0);
        // `b` está fundiendo justo cuando toca rotar (proxima_rot = 60).
        b.siguiente(59.5);
        b.sincronizar_con(&a, true, 59.5);
        assert!(b.en_fundido());
        for t in [60.0, 60.5, 61.0, 61.6, 62.0] {
            a.tick(t);
            b.tick(t);
        }
        assert_eq!(a.firma_escena(), b.firma_escena());
        assert_eq!(a.proxima_rot, Some(120.0));
        assert_eq!(b.proxima_rot, Some(120.0));
    }

    #[test]
    fn rotacion_automatica_tras_retraso_grande_cuenta_desde_t() {
        let d = dos();
        let c = cfg(d.path(), 1);
        let mut a = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        a.tick(0.0);
        // Pausa larga: el primer tick llega mucho después de lo previsto (60).
        a.tick(100.0);
        assert_eq!(a.proxima_rot, Some(160.0));
    }

    #[test]
    fn sincronizar_con_alinea_un_rotador_atrasado() {
        let d = dos();
        let c = cfg(d.path(), 1);
        let mut a = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        let mut b = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        // `a` rota dos veces; `b` estuvo parado.
        for t in [0.0, 60.0, 65.0, 120.0, 125.0] {
            a.tick(t);
        }
        b.tick(0.0);
        assert_ne!(a.firma_escena(), b.firma_escena());
        b.sincronizar_con(&a, false, 125.0);
        b.tick(125.0);
        assert_eq!(a.firma_escena(), b.firma_escena());
        assert_eq!(a.proximo_tick(125.0), b.proximo_tick(125.0));
        // A partir de aquí siguen igual.
        for t in [125.5, 180.0, 185.0, 240.0] {
            a.tick(t);
            b.tick(t);
            assert_eq!(a.firma_escena(), b.firma_escena(), "t={t}");
        }
    }

    #[test]
    fn reanudar_con_escena_distinta_funde_desde_el_marco_congelado() {
        let d = dos();
        let c = cfg(d.path(), 1);
        let mut a = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        let mut b = Rotador::new(d.path(), &c, 64, 48, 0.0, 9);
        for t in [0.0, 60.0, 65.0] {
            a.tick(t);
        }
        b.tick(0.0);
        let congelado = b.marco().data().to_vec();
        assert_ne!(a.firma_escena(), b.firma_escena());
        b.sincronizar_con(&a, true, 65.0);
        assert_eq!(a.firma_escena(), b.firma_escena());
        b.tick(65.0);
        // Primer cuadro: sigue siendo el congelado (a = 0), no la escena nueva.
        let (saliente, alfa) = b.fundido().expect("fundido en curso");
        assert_eq!(alfa, 0.0);
        assert_eq!(saliente.data(), &congelado[..]);
        // Al acabar el fundido queda sincronizado.
        b.tick(65.0 + 10.0);
        assert!(!b.en_fundido());
        assert_eq!(a.firma_escena(), b.firma_escena());
    }

    #[test]
    fn repintar_no_cambia_marco_ni_estado() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 1), 64, 48, 0.0, 1);
        r.tick(0.0);
        let marco = r.marco().data().to_vec();
        let prox = r.proximo_tick(1.0);
        // Pasado el plazo de rotación, repintar no rota ni inicia fundido.
        let rects = r.repintar(500.0);
        assert_eq!(rects, vec![r.rect_total()]);
        assert!(!r.en_fundido());
        assert_eq!(r.marco().data(), &marco[..]);
        assert_eq!(r.proximo_tick(1.0), prox);
        assert_eq!(r.escena_actual(), Some("A"));
    }

    #[test]
    fn carpeta_vacia_negro() {
        let d = tempfile::tempdir().unwrap();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 1), 64, 48, 0.0, 1);
        assert!(todo_negro(r.marco()));
        assert_eq!(r.proximo_tick(1.0), Some(1.0)); // primer cuadro negro
        assert_eq!(r.tick(1.0).len(), 1);
        assert_eq!(r.proximo_tick(2.0), None);
        assert!(!r.avisos().is_empty());
        assert_eq!(r.escena_actual(), None);
    }

    #[test]
    fn carpeta_inexistente_negro() {
        let d = tempfile::tempdir().unwrap();
        let c = d.path().join("no-existe");
        let mut r = Rotador::new(&c, &cfg(&c, 1), 64, 48, 0.0, 1);
        r.tick(0.0);
        assert!(todo_negro(r.marco()));
        assert_eq!(r.proximo_tick(5.0), None);
        assert!(!r.avisos().is_empty());
    }

    #[test]
    fn aparece_escena_valida() {
        let d = tempfile::tempdir().unwrap();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 64, 48, 0.0, 1);
        assert_eq!(r.escena_actual(), None);
        fs::write(d.path().join("a.toml"), A).unwrap();
        r.recargar_lista(1.0);
        assert_eq!(r.escena_actual(), Some("A"));
        r.tick(1.0);
        assert!(!todo_negro(r.marco()));
    }

    #[test]
    fn rota_a_su_hora() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 1), 64, 48, 0.0, 1);
        r.tick(0.0);
        assert_eq!(r.escena_actual(), Some("A"));
        assert!(r.proximo_tick(1.0).is_some_and(|n| n <= 60.0));
        r.tick(59.0);
        assert_eq!(r.escena_actual(), Some("A"));
        r.tick(60.0); // empieza el fundido
        assert!(r.fundido.is_some());
        r.tick(61.5);
        assert_eq!(r.escena_actual(), Some("B"));
        assert!(r.fundido.is_none());
    }

    #[test]
    fn rotar_cero_no_rota() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 64, 48, 0.0, 1);
        r.tick(0.0);
        for t in [60.0, 3600.0, 1e6] {
            r.tick(t);
            assert_eq!(r.escena_actual(), Some("A"));
        }
        assert!(r.fundido.is_none());
        assert_eq!(r.proximo_tick(10.0), None);
    }

    #[test]
    fn recarga_invalida_conserva_anterior() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 64, 48, 0.0, 1);
        r.tick(0.0);
        let antes = r.marco().data().to_vec();
        r.avisos();
        fs::write(d.path().join("a.toml"), "esto = [no es toml").unwrap();
        r.recargar_actual(1.0);
        assert_eq!(r.escena_actual(), Some("A"));
        assert!(!r.avisos().is_empty());
        r.tick(1.0);
        assert_eq!(r.marco().data(), &antes[..]);
    }

    #[test]
    fn fundido_exacto_a_medias_con_poca_diferencia() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.toml"), "nombre=\"A\"\nfondo=\"#101010\"\n").unwrap();
        fs::write(d.path().join("b.toml"), "nombre=\"B\"\nfondo=\"#151515\"\n").unwrap();
        let mut c = cfg(d.path(), 1);
        c.fps_max = 60;
        let mut r = Rotador::new(d.path(), &c, 8, 8, 0.0, 1);
        r.tick(0.0);
        let mut t = 60.0;
        while t < 60.75 {
            r.tick(t);
            t += 1.0 / 60.0;
        }
        r.tick(60.75);
        let (cong, a) = r.fundido().unwrap();
        assert!((a - 0.5).abs() < 1e-6);
        let mut out = vec![0u8; cong.data().len()];
        mezclar_marcos(cong.data(), r.marco().data(), a, &mut out);
        // 16 -> 21, mitad = 18,5
        assert!(out.chunks(4).all(|p| (18..=19).contains(&p[0])));
    }

    #[test]
    fn recargar_actual_en_fundido_no_corta() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 1), 64, 48, 0.0, 1);
        r.tick(0.0);
        r.tick(60.0);
        r.tick(60.5);
        assert_eq!(r.escena_actual(), Some("B"));
        fs::write(
            d.path().join("b.toml"),
            "nombre = \"B\"\nfondo = \"#505050\"\n",
        )
        .unwrap();
        r.recargar_actual(60.6);
        assert!(r.en_fundido());
        r.tick(60.75);
        assert!(r.en_fundido());
        r.tick(61.5);
        assert!(!r.en_fundido());
        let esc = Escena::cargar(&d.path().join("b.toml")).unwrap();
        let ref_ = Motor::render_completo(&esc, d.path(), 64, 48, 1.0, 1, 61.5);
        assert_eq!(r.marco().data(), ref_.data());
    }

    #[test]
    fn recargar_lista_informa_si_cargo() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 8, 8, 0.0, 1);
        assert!(!r.recargar_lista(1.0)); // la actual sigue en la lista
        fs::remove_file(d.path().join("a.toml")).unwrap();
        assert!(r.recargar_lista(2.0));
        assert_eq!(r.escena_actual(), Some("B"));
    }

    #[test]
    fn fundido_completo_al_final() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 1), 64, 48, 0.0, 1);
        r.tick(0.0);
        r.tick(60.0);
        r.tick(60.75);
        assert!(r.fundido.is_some());
        r.tick(61.5);
        assert!(r.fundido.is_none());
        let esc = Escena::cargar(&d.path().join("b.toml")).unwrap();
        let ref_ = Motor::render_completo(&esc, d.path(), 64, 48, 1.0, 1, 61.5);
        assert_eq!(r.marco().data(), ref_.data());
    }

    #[test]
    fn escena_nueva_hereda_la_region_visible() {
        let d = dos();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 64, 48, 0.0, 1);
        let izq = Rect {
            x: 0,
            y: 0,
            w: 32,
            h: 48,
        };
        r.fijar_visible(Some(vec![izq]));
        r.tick(0.0);
        r.siguiente(0.0);
        // Fundido completo y varios ticks más con la escena B.
        let mut t = 0.0;
        while t < FUNDIDO_S + 1.0 {
            t += 0.1;
            let rects = r.tick(t);
            if !r.en_fundido() && t > FUNDIDO_S + 0.3 {
                for q in &rects {
                    assert!(q.x >= 0 && q.x as u32 + q.w <= 32, "fuera: {q:?}");
                }
            }
        }
        assert_eq!(r.escena_actual(), Some("B"));
        // Tras el fundido el motor volvió a pintar solo la parte visible.
        assert!(!r.en_fundido());
        r.tick(t + 1.0);
        for q in r.tick(t + 2.0) {
            assert!(q.x >= 0 && q.x as u32 + q.w <= 32, "fuera: {q:?}");
        }
    }

    fn derecha_pintada(p: &Pixmap) -> bool {
        (0..48usize).any(|y| {
            (32..64usize).any(|x| {
                let i = (y * 64 + x) * 4;
                p.data()[i..i + 4] != [0x40, 0x30, 0x20, 255]
            })
        })
    }

    #[test]
    fn fundido_pinta_todo_aunque_haya_region_y_congela_saliente_completo() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.toml"), B.replace("\"B\"", "\"A\"")).unwrap();
        fs::write(d.path().join("b.toml"), B).unwrap();
        let mut r = Rotador::new(d.path(), &cfg(d.path(), 0), 64, 48, 0.0, 1);
        let izq = Rect {
            x: 0,
            y: 0,
            w: 32,
            h: 48,
        };
        r.fijar_visible(Some(vec![izq]));
        r.tick(0.0);
        // Solo la mitad izquierda del saliente está pintada.
        assert!(!derecha_pintada(r.marco()));
        r.siguiente(0.1);
        assert!(r.en_fundido());
        // El saliente congelado salió completo (también la zona tapada).
        let (buf, _) = r.fundido().unwrap();
        assert!(derecha_pintada(buf));
        // El entrante también se pinta entero mientras dura el fundido.
        r.tick(0.2);
        assert!(r.en_fundido() && derecha_pintada(r.marco()));
        // Al terminar vuelve a la región visible.
        r.tick(0.1 + FUNDIDO_S + 0.1);
        assert!(!r.en_fundido());
        r.tick(0.1 + FUNDIDO_S + 1.0);
        for q in r.tick(0.1 + FUNDIDO_S + 2.0) {
            assert!(q.x >= 0 && q.x as u32 + q.w <= 32, "fuera: {q:?}");
        }
    }
}
