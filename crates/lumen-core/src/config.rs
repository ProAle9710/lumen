use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orden {
    Alfabetico,
    Aleatorio,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub carpeta: PathBuf,
    pub fps_max: u32,
    pub rotar_cada: u32,
    pub orden: Orden,
    /// Escena (nombre sin extensión) que va siempre la primera; vacío = desactivado.
    pub primera: String,
    pub pausar_con_foco: bool,
    pub pausar_maximizada: bool,
    /// Solo pintar la parte visible del fondo (la extensión envía `visible todo` si es false).
    pub solo_visible: bool,
    /// Pausar con ahorro de batería (lo usa la extensión GNOME y el motor en Windows).
    pub pausar_ahorro: bool,
    pub escala: f32,
    pub binario: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let home = home();
        let exp = |s: &str| expandir_con(s, home.as_deref()).unwrap_or_else(|_| PathBuf::from(s));
        let (carpeta, binario) = rutas_por_defecto(&exp);
        Config {
            carpeta,
            fps_max: 10,
            rotar_cada: 10,
            orden: Orden::Alfabetico,
            primera: "ascii-faro".to_string(),
            pausar_con_foco: false,
            pausar_maximizada: true,
            // Desactivada por defecto hasta probarla en vivo; después pasará a true.
            solo_visible: false,
            pausar_ahorro: true,
            escala: 1.0,
            binario,
        }
    }
}

/// Carpeta personal: `$HOME` (y `%USERPROFILE%` en Windows si falta).
fn home() -> Option<String> {
    let h = std::env::var("HOME").ok();
    #[cfg(windows)]
    let h = h.or_else(|| std::env::var("USERPROFILE").ok());
    h
}

/// Linux: la ruta de usuario (`~/.local/...`) si existe; si no, la de sistema (RPM).
#[cfg(not(windows))]
fn rutas_por_defecto(exp: &dyn Fn(&str) -> PathBuf) -> (PathBuf, PathBuf) {
    rutas_linux(exp, &|p| p.exists())
}

#[cfg(not(windows))]
fn rutas_linux(
    exp: &dyn Fn(&str) -> PathBuf,
    existe: &dyn Fn(&Path) -> bool,
) -> (PathBuf, PathBuf) {
    let elegir = |usuario: &str, sistema: &str| {
        let u = exp(usuario);
        if existe(&u) {
            u
        } else {
            PathBuf::from(sistema)
        }
    };
    (
        elegir("~/.local/share/lumen/escenas", "/usr/share/lumen/escenas"),
        elegir("~/.local/bin/lumen", "/usr/bin/lumen"),
    )
}

/// Windows: escenas junto al ejecutable.
#[cfg(windows)]
fn rutas_por_defecto(_exp: &dyn Fn(&str) -> PathBuf) -> (PathBuf, PathBuf) {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("lumen.exe"));
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    (dir.join("escenas"), exe)
}

/// Expande un `~` inicial con `home`. Sin `home`, deja la ruta tal cual y avisa.
fn expandir_con(s: &str, home: Option<&str>) -> Result<PathBuf, String> {
    let resto = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/")
            .or_else(|| s.strip_prefix("~\\").filter(|_| cfg!(windows)))
    };
    match (resto, home) {
        (Some(r), Some(h)) => Ok(if r.is_empty() {
            PathBuf::from(h)
        } else {
            Path::new(h).join(r)
        }),
        (Some(_), None) => Err(format!(
            "$HOME no está definido: no se puede expandir \"{s}\""
        )),
        (None, _) => Ok(PathBuf::from(s)),
    }
}

fn expandir(s: &str, avisos: &mut Vec<String>) -> PathBuf {
    match expandir_con(s, home().as_deref()) {
        Ok(p) => p,
        Err(e) => {
            avisos.push(e);
            PathBuf::from(s)
        }
    }
}

fn entero(v: &toml::Value) -> Option<i64> {
    match v {
        toml::Value::Integer(i) => Some(*i),
        toml::Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Some(*f as i64),
        _ => None,
    }
}

fn flotante(v: &toml::Value) -> Option<f64> {
    match v {
        toml::Value::Float(f) => Some(*f),
        toml::Value::Integer(i) => Some(*i as f64),
        _ => None,
    }
}

impl Config {
    pub fn desde_str(s: &str) -> (Config, Vec<String>) {
        match Self::desde_str_estricto(s) {
            Ok(r) => r,
            Err(e) => (
                Config::default(),
                vec![format!(
                    "config.toml inválido, se usan los valores por defecto: {e}"
                )],
            ),
        }
    }

    /// Como `desde_str`, pero un TOML roto es `Err` en vez de valores por defecto.
    pub fn desde_str_estricto(s: &str) -> Result<(Config, Vec<String>), String> {
        let mut cfg = Config::default();
        let mut avisos = Vec::new();
        let tabla: toml::Table = s.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let tipo_malo = |clave: &str, esperado: &str, avisos: &mut Vec<String>| {
            avisos.push(format!(
                "{clave}: se esperaba {esperado}, se usa el valor por defecto"
            ));
        };
        if let Some(v) = tabla.get("carpeta") {
            match v.as_str() {
                Some(t) => cfg.carpeta = expandir(t, &mut avisos),
                None => tipo_malo("carpeta", "texto", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("binario") {
            match v.as_str() {
                Some(t) => cfg.binario = expandir(t, &mut avisos),
                None => tipo_malo("binario", "texto", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("fps_max") {
            match entero(v) {
                Some(n) => cfg.fps_max = ajustar("fps_max", n, 1, 60, &mut avisos),
                None => tipo_malo("fps_max", "un entero", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("rotar_cada") {
            match entero(v) {
                Some(n) => cfg.rotar_cada = ajustar("rotar_cada", n, 0, 1440, &mut avisos),
                None => tipo_malo("rotar_cada", "un entero", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("escala") {
            match flotante(v) {
                Some(f) if f.is_finite() => {
                    let aj = f.clamp(0.25, 1.0);
                    if aj != f {
                        avisos.push(format!(
                            "escala = {f} fuera de rango (0.25–1.0), se usa {aj}"
                        ));
                    }
                    cfg.escala = aj as f32;
                }
                _ => tipo_malo("escala", "un número", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("orden") {
            match v.as_str() {
                Some(o) => match o.trim().to_lowercase().as_str() {
                    "alfabetico" | "alfabético" => cfg.orden = Orden::Alfabetico,
                    "aleatorio" => cfg.orden = Orden::Aleatorio,
                    _ => avisos.push(format!(
                        "orden = \"{o}\" desconocido (usa \"alfabetico\" o \"aleatorio\"), se usa \"alfabetico\""
                    )),
                },
                None => tipo_malo("orden", "texto", &mut avisos),
            }
        }
        if let Some(v) = tabla.get("primera") {
            match v.as_str() {
                Some(p) => cfg.primera = p.trim().to_string(),
                None => tipo_malo("primera", "texto", &mut avisos),
            }
        }
        for (clave, campo) in [
            ("pausar_con_foco", &mut cfg.pausar_con_foco),
            ("pausar_maximizada", &mut cfg.pausar_maximizada),
            ("solo_visible", &mut cfg.solo_visible),
            ("pausar_ahorro", &mut cfg.pausar_ahorro),
        ] {
            if let Some(v) = tabla.get(clave) {
                match v.as_bool() {
                    Some(b) => *campo = b,
                    None => tipo_malo(clave, "true o false", &mut avisos),
                }
            }
        }
        Ok((cfg, avisos))
    }

    /// Para recargas en caliente: archivo ausente = valores por defecto, pero
    /// un archivo ilegible o roto (p. ej. a medio guardar) es `Err` para que
    /// quien llama conserve la configuración actual.
    pub fn recargar(ruta: &Path) -> Result<(Config, Vec<String>), String> {
        if matches!(std::fs::metadata(ruta), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Ok((Config::default(), Vec::new()));
        }
        let b = crate::archivo::leer_limitado(ruta, crate::MAX_ARCHIVO)?;
        let s =
            String::from_utf8(b).map_err(|_| format!("{} no es UTF-8 válido", ruta.display()))?;
        Self::desde_str_estricto(&s).map_err(|e| format!("{}: {e}", ruta.display()))
    }

    /// Archivo ausente = valores por defecto sin error.
    pub fn cargar(ruta: &Path) -> (Config, Vec<String>) {
        if matches!(std::fs::metadata(ruta), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return (Config::default(), Vec::new());
        }
        match crate::archivo::leer_limitado(ruta, crate::MAX_ARCHIVO) {
            Ok(b) => match String::from_utf8(b) {
                Ok(s) => Config::desde_str(&s),
                Err(_) => (
                    Config::default(),
                    vec![format!("{} no es UTF-8 válido", ruta.display())],
                ),
            },
            Err(e) => (Config::default(), vec![e]),
        }
    }
}

fn ajustar(nombre: &str, v: i64, min: i64, max: i64, avisos: &mut Vec<String>) -> u32 {
    let aj = v.clamp(min, max);
    if aj != v {
        avisos.push(format!(
            "{nombre} = {v} fuera de rango ({min}–{max}), se usa {aj}"
        ));
    }
    aj as u32
}

/// Cadena TOML segura para un valor de texto (literal si se puede, si no escapada).
pub fn toml_cadena(s: &str) -> String {
    if s.contains(['\'', '\n', '\r']) {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => o.push_str("\\\""),
                '\\' => o.push_str("\\\\"),
                '\n' => o.push_str("\\n"),
                '\r' => o.push_str("\\r"),
                c => o.push(c),
            }
        }
        o.push('"');
        o
    } else {
        format!("'{s}'")
    }
}

/// Devuelve `texto` con `clave = valor` actualizada o añadida, conservando el
/// resto (comentarios, otras claves, tablas). Las claves nuevas van antes de la
/// primera tabla `[...]`; solo se busca la clave en el nivel superior.
pub fn con_clave(texto: &str, clave: &str, valor: &str) -> String {
    let nl = if texto.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lineas: Vec<&str> = texto.split_inclusive('\n').collect();
    let tabla = lineas
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .unwrap_or(lineas.len());
    let nueva = |fin: &str| format!("{clave} = {valor}{fin}");
    let existente = lineas[..tabla].iter().position(|l| {
        l.trim_start()
            .strip_prefix(clave)
            .is_some_and(|r| r.trim_start().starts_with('='))
    });
    let mut salida: Vec<String> = lineas.drain(..).map(str::to_owned).collect();
    match existente {
        Some(i) => {
            let fin = if salida[i].ends_with("\r\n") {
                "\r\n"
            } else if salida[i].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            salida[i] = nueva(fin);
        }
        None => {
            // Tras la última línea no vacía previa a la primera tabla.
            let mut pos = tabla;
            while pos > 0 && salida[pos - 1].trim().is_empty() {
                pos -= 1;
            }
            if pos > 0 && !salida[pos - 1].ends_with('\n') {
                salida[pos - 1].push_str(nl);
            }
            salida.insert(pos, nueva(nl));
        }
    }
    salida.concat()
}

/// Actualiza o añade `clave = valor` en el archivo de configuración (lo crea,
/// con su directorio, si no existe).
pub fn guardar_clave(ruta: &Path, clave: &str, valor: &str) -> Result<(), String> {
    let actual = match std::fs::metadata(ruta) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        _ => {
            let b = crate::archivo::leer_limitado(ruta, crate::MAX_ARCHIVO)?;
            String::from_utf8(b).map_err(|_| format!("{} no es UTF-8 válido", ruta.display()))?
        }
    };
    if let Some(dir) = ruta.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Escritura atómica: el vigilante nunca ve un archivo a medias.
    let mut nombre = ruta.file_name().unwrap_or_default().to_os_string();
    nombre.push(".tmp");
    let tmp = ruta.with_file_name(nombre);
    let res = std::fs::write(&tmp, con_clave(&actual, clave, valor))
        .and_then(|()| std::fs::rename(&tmp, ruta));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| format!("{}: {e}", ruta.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recargar_distingue_ausente_de_rota() {
        let d = std::env::temp_dir().join(format!("lumen-test-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let r = d.join("config.toml");
        let _ = std::fs::remove_file(&r);
        assert_eq!(Config::recargar(&r).unwrap().0, Config::default());
        std::fs::write(&r, "fps_max = [").unwrap();
        assert!(Config::recargar(&r).is_err());
        std::fs::write(&r, "fps_max = 7").unwrap();
        assert_eq!(Config::recargar(&r).unwrap().0.fps_max, 7);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(not(windows))]
    #[test]
    fn config_defaults() {
        let (c, avisos) = Config::desde_str("");
        assert!(avisos.is_empty());
        assert_eq!(c, Config::default());
        // Las rutas dependen de qué exista en el HOME real: se comprueban en
        // `rutas_linux_usuario_o_sistema` con un HOME temporal.
        #[cfg(not(windows))]
        {
            let home = std::env::var("HOME").unwrap();
            let u = Path::new(&home).join(".local/share/lumen/escenas");
            assert!(c.carpeta == u || c.carpeta == Path::new("/usr/share/lumen/escenas"));
            let b = Path::new(&home).join(".local/bin/lumen");
            assert!(c.binario == b || c.binario == Path::new("/usr/bin/lumen"));
        }
        assert_eq!(c.fps_max, 10);
        assert_eq!(c.rotar_cada, 10);
        assert_eq!(c.orden, Orden::Alfabetico);
        assert!(!c.pausar_con_foco && c.pausar_maximizada && c.pausar_ahorro);
        assert!(!c.solo_visible);
        assert_eq!(c.escala, 1.0);
    }

    #[cfg(not(windows))]
    #[test]
    fn rutas_linux_usuario_o_sistema() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path().to_str().unwrap().to_string();
        let exp = |s: &str| expandir_con(s, Some(&h)).unwrap();
        let sistema = (
            PathBuf::from("/usr/share/lumen/escenas"),
            PathBuf::from("/usr/bin/lumen"),
        );
        assert_eq!(rutas_linux(&exp, &|p| p.exists()), sistema);
        std::fs::create_dir_all(t.path().join(".local/share/lumen/escenas")).unwrap();
        std::fs::create_dir_all(t.path().join(".local/bin")).unwrap();
        std::fs::write(t.path().join(".local/bin/lumen"), "").unwrap();
        assert_eq!(
            rutas_linux(&exp, &|p| p.exists()),
            (
                t.path().join(".local/share/lumen/escenas"),
                t.path().join(".local/bin/lumen")
            )
        );
    }

    #[test]
    fn config_clamps() {
        let (c, avisos) = Config::desde_str("fps_max = 500\nescala = 0.1\nrotar_cada = 99999\n");
        assert_eq!(c.fps_max, 60);
        assert_eq!(c.escala, 0.25);
        assert_eq!(c.rotar_cada, 1440);
        assert_eq!(avisos.len(), 3);
    }

    #[test]
    fn config_tolera_monitores() {
        let (c, avisos) = Config::desde_str(
            "orden = \"aleatorio\"\nclave_rara = 3\n[monitores]\nHDMI-1 = \"x\"\n",
        );
        assert!(avisos.is_empty(), "{avisos:?}");
        assert_eq!(c.orden, Orden::Aleatorio);
    }

    #[test]
    fn tipo_erroneo_solo_afecta_a_su_clave() {
        let (c, avisos) = Config::desde_str("fps_max = \"10\"\nrotar_cada = 5\nescala = 1\n");
        assert_eq!(c.fps_max, 10);
        assert_eq!(c.rotar_cada, 5);
        assert_eq!(c.escala, 1.0);
        assert_eq!(avisos.len(), 1, "{avisos:?}");
        let (c, avisos) = Config::desde_str("rotar_cada = 5.0\nfps_max = 2.5\n");
        assert_eq!(c.rotar_cada, 5);
        assert_eq!(avisos.len(), 1);
    }

    #[test]
    fn toml_roto_da_defaults() {
        let (c, avisos) = Config::desde_str("fps_max = = 3");
        assert_eq!(c, Config::default());
        assert_eq!(avisos.len(), 1);
    }

    #[test]
    fn sin_home_no_expande() {
        assert!(expandir_con("~/x", None).is_err());
        assert_eq!(expandir_con("/a/b", None).unwrap(), PathBuf::from("/a/b"));
        assert_eq!(
            expandir_con("~/x", Some("/h")).unwrap(),
            PathBuf::from("/h/x")
        );
    }

    #[test]
    fn primera_por_defecto_y_parseo() {
        assert_eq!(Config::default().primera, "ascii-faro");
        let (c, a) = Config::desde_str("primera = \"otra\"\n");
        assert_eq!(c.primera, "otra");
        assert!(a.is_empty());
        let (c, _) = Config::desde_str("primera = \"\"\n");
        assert_eq!(c.primera, "");
        let (c, a) = Config::desde_str("primera = 3\n");
        assert_eq!(c.primera, "ascii-faro");
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn orden_acepta_acento_y_mayusculas() {
        let (c, a) = Config::desde_str("orden = \"Alfabético\"\n");
        assert_eq!(c.orden, Orden::Alfabetico);
        assert!(a.is_empty());
        let (c, a) = Config::desde_str("orden = \"ALEATORIO\"\n");
        assert_eq!(c.orden, Orden::Aleatorio);
        assert!(a.is_empty());
    }

    #[test]
    fn config_enorme_se_rechaza() {
        let dir = std::env::temp_dir().join(format!("lumen-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("config.toml");
        std::fs::write(&ruta, "#".repeat((crate::MAX_ARCHIVO + 1) as usize)).unwrap();
        let (c, avisos) = Config::cargar(&ruta);
        assert_eq!(c, Config::default());
        assert_eq!(avisos.len(), 1);
        assert!(avisos[0].contains("1 MiB"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn config_ausente_es_default() {
        let (c, avisos) = Config::cargar(Path::new("/no/existe/config.toml"));
        assert_eq!(c, Config::default());
        assert!(avisos.is_empty());
    }

    #[test]
    fn con_clave_actualiza_y_conserva() {
        let t = "# hola\nfps_max = 10 # x\nrotar_cada = 5\n";
        assert_eq!(
            con_clave(t, "fps_max", "30"),
            "# hola\nfps_max = 30\nrotar_cada = 5\n"
        );
        // Una clave con prefijo común no se confunde.
        assert_eq!(
            con_clave("fps_max_x = 1\n", "fps_max", "3"),
            "fps_max_x = 1\nfps_max = 3\n"
        );
    }

    #[test]
    fn con_clave_inserta_antes_de_tabla() {
        let t = "fps_max = 10\n\n[monitores]\nHDMI-1 = \"x\"\n";
        assert_eq!(
            con_clave(t, "rotar_cada", "0"),
            "fps_max = 10\nrotar_cada = 0\n\n[monitores]\nHDMI-1 = \"x\"\n"
        );
        // Una clave igual dentro de una tabla no se toca.
        let t = "[monitores]\nfps_max = 1\n";
        assert_eq!(
            con_clave(t, "fps_max", "2"),
            "fps_max = 2\n[monitores]\nfps_max = 1\n"
        );
    }

    #[test]
    fn con_clave_vacio_sin_salto_y_crlf() {
        assert_eq!(con_clave("", "a", "1"), "a = 1\n");
        assert_eq!(con_clave("b = 2", "a", "1"), "b = 2\na = 1\n");
        assert_eq!(
            con_clave("b = 2\r\nc = 3\r\n", "a", "1"),
            "b = 2\r\nc = 3\r\na = 1\r\n"
        );
        assert_eq!(
            con_clave("a = 0\r\nb = 2\r\n", "a", "1"),
            "a = 1\r\nb = 2\r\n"
        );
    }

    #[test]
    fn toml_cadena_ida_y_vuelta() {
        for s in [r"C:\Users\a b\escenas", "it's", "l1\nl2 \"q\" \\"] {
            let (c, avisos) = Config::desde_str(&format!("carpeta = {}\n", toml_cadena(s)));
            assert!(avisos.is_empty(), "{avisos:?}");
            assert_eq!(c.carpeta, PathBuf::from(s));
        }
    }

    #[test]
    fn guardar_clave_crea_directorio_y_recarga() {
        let d = std::env::temp_dir().join(format!("lumen-test-gc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let r = d.join("sub/config.toml");
        guardar_clave(&r, "pausar_ahorro", "false").unwrap();
        guardar_clave(&r, "fps_max", "15").unwrap();
        guardar_clave(&r, "fps_max", "30").unwrap();
        let c = Config::recargar(&r).unwrap().0;
        assert!(!c.pausar_ahorro);
        assert_eq!(c.fps_max, 30);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn solo_visible_se_lee_y_guarda() {
        let (c, a) = Config::desde_str("solo_visible = false\n");
        assert!(a.is_empty() && !c.solo_visible);
        let (c, a) = Config::desde_str("solo_visible = true\n");
        assert!(a.is_empty() && c.solo_visible);
        let (c, a) = Config::desde_str("solo_visible = 3\n");
        assert!(!c.solo_visible);
        assert_eq!(a.len(), 1);
        assert_eq!(
            con_clave("fps_max = 5\n", "solo_visible", "false"),
            "fps_max = 5\nsolo_visible = false\n"
        );
    }
}
