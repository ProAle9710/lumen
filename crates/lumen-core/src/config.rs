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
    pub pausar_con_foco: bool,
    pub pausar_maximizada: bool,
    pub escala: f32,
    pub binario: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        let home = std::env::var("HOME").ok();
        let exp = |s: &str| expandir_con(s, home.as_deref()).unwrap_or_else(|_| PathBuf::from(s));
        Config {
            carpeta: exp("~/.local/share/lumen/escenas"),
            fps_max: 10,
            rotar_cada: 10,
            orden: Orden::Alfabetico,
            pausar_con_foco: false,
            pausar_maximizada: true,
            escala: 1.0,
            binario: exp("~/.local/bin/lumen"),
        }
    }
}

/// Expande un `~` inicial con `home`. Sin `home`, deja la ruta tal cual y avisa.
fn expandir_con(s: &str, home: Option<&str>) -> Result<PathBuf, String> {
    let resto = if s == "~" {
        Some("")
    } else {
        s.strip_prefix("~/")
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
    match expandir_con(s, std::env::var("HOME").ok().as_deref()) {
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
        for (clave, campo) in [
            ("pausar_con_foco", &mut cfg.pausar_con_foco),
            ("pausar_maximizada", &mut cfg.pausar_maximizada),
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

    #[test]
    fn config_defaults() {
        let (c, avisos) = Config::desde_str("");
        assert!(avisos.is_empty());
        assert_eq!(c, Config::default());
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            c.carpeta,
            Path::new(&home).join(".local/share/lumen/escenas")
        );
        assert_eq!(c.binario, Path::new(&home).join(".local/bin/lumen"));
        assert_eq!(c.fps_max, 10);
        assert_eq!(c.rotar_cada, 10);
        assert_eq!(c.orden, Orden::Alfabetico);
        assert!(!c.pausar_con_foco && c.pausar_maximizada);
        assert_eq!(c.escala, 1.0);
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
}
