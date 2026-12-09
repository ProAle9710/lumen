use serde::Deserialize;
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
        Config {
            carpeta: expandir_tilde("~/.local/share/lumen/escenas"),
            fps_max: 10,
            rotar_cada: 10,
            orden: Orden::Alfabetico,
            pausar_con_foco: true,
            pausar_maximizada: true,
            escala: 1.0,
            binario: expandir_tilde("~/.local/bin/lumen"),
        }
    }
}

#[derive(Deserialize, Default)]
struct Crudo {
    carpeta: Option<String>,
    fps_max: Option<i64>,
    rotar_cada: Option<i64>,
    orden: Option<String>,
    pausar_con_foco: Option<bool>,
    pausar_maximizada: Option<bool>,
    escala: Option<f64>,
    binario: Option<String>,
}

/// Expande un `~` inicial con `$HOME`.
fn expandir_tilde(s: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    if s == "~" {
        PathBuf::from(home)
    } else if let Some(r) = s.strip_prefix("~/") {
        Path::new(&home).join(r)
    } else {
        PathBuf::from(s)
    }
}

impl Config {
    pub fn desde_str(s: &str) -> (Config, Vec<String>) {
        let mut cfg = Config::default();
        let mut avisos = Vec::new();
        let crudo: Crudo = match toml::from_str(s) {
            Ok(c) => c,
            Err(e) => {
                avisos.push(format!("config.toml inválido, se usan los valores por defecto: {e}"));
                return (cfg, avisos);
            }
        };
        if let Some(c) = crudo.carpeta {
            cfg.carpeta = expandir_tilde(&c);
        }
        if let Some(b) = crudo.binario {
            cfg.binario = expandir_tilde(&b);
        }
        if let Some(v) = crudo.fps_max {
            cfg.fps_max = ajustar("fps_max", v, 1, 60, &mut avisos);
        }
        if let Some(v) = crudo.rotar_cada {
            cfg.rotar_cada = ajustar("rotar_cada", v, 0, 1440, &mut avisos);
        }
        if let Some(v) = crudo.escala {
            let aj = v.clamp(0.25, 1.0);
            if aj != v || v.is_nan() {
                avisos.push(format!("escala = {v} fuera de rango (0.25–1.0), se usa {aj}"));
            }
            cfg.escala = if v.is_nan() { 1.0 } else { aj as f32 };
        }
        if let Some(o) = crudo.orden {
            match o.trim().to_lowercase().as_str() {
                "alfabetico" => cfg.orden = Orden::Alfabetico,
                "aleatorio" => cfg.orden = Orden::Aleatorio,
                _ => avisos.push(format!(
                    "orden = \"{o}\" desconocido (usa \"alfabetico\" o \"aleatorio\"), se usa \"alfabetico\""
                )),
            }
        }
        if let Some(v) = crudo.pausar_con_foco {
            cfg.pausar_con_foco = v;
        }
        if let Some(v) = crudo.pausar_maximizada {
            cfg.pausar_maximizada = v;
        }
        (cfg, avisos)
    }

    /// Archivo ausente = valores por defecto sin error.
    pub fn cargar(ruta: &Path) -> (Config, Vec<String>) {
        match std::fs::read_to_string(ruta) {
            Ok(s) => Config::desde_str(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), Vec::new()),
            Err(e) => (
                Config::default(),
                vec![format!("no se pudo leer {}: {e}", ruta.display())],
            ),
        }
    }
}

fn ajustar(nombre: &str, v: i64, min: i64, max: i64, avisos: &mut Vec<String>) -> u32 {
    let aj = v.clamp(min, max);
    if aj != v {
        avisos.push(format!("{nombre} = {v} fuera de rango ({min}–{max}), se usa {aj}"));
    }
    aj as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults() {
        let (c, avisos) = Config::desde_str("");
        assert!(avisos.is_empty());
        assert_eq!(c, Config::default());
        let home = std::env::var("HOME").unwrap();
        assert_eq!(c.carpeta, Path::new(&home).join(".local/share/lumen/escenas"));
        assert_eq!(c.binario, Path::new(&home).join(".local/bin/lumen"));
        assert_eq!(c.fps_max, 10);
        assert_eq!(c.rotar_cada, 10);
        assert_eq!(c.orden, Orden::Alfabetico);
        assert!(c.pausar_con_foco && c.pausar_maximizada);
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
    fn config_ausente_es_default() {
        let (c, avisos) = Config::cargar(Path::new("/no/existe/config.toml"));
        assert_eq!(c, Config::default());
        assert!(avisos.is_empty());
    }
}
