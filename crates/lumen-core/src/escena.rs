use crate::color::Color;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Fondo {
    Color(Color),
    Degradado {
        de: Color,
        a: Color,
        #[serde(default)]
        angulo: f32,
    },
}

/// Cada capa interpreta sus `params` en su constructor; así un tipo
/// desconocido no rompe el parseo de la escena.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CapaDef {
    pub tipo: String,
    #[serde(flatten)]
    pub params: toml::Table,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Escena {
    pub nombre: String,
    pub fondo: Fondo,
    pub capas: Vec<CapaDef>,
    pub avisos: Vec<String>,
}

#[derive(Deserialize)]
struct Crudo {
    nombre: Option<String>,
    fondo: Option<Fondo>,
    #[serde(default)]
    capa: Vec<CapaDef>,
}

const NEGRO: Color = Color { r: 0, g: 0, b: 0, a: 255 };

impl Escena {
    pub fn desde_str(s: &str) -> Result<Escena, String> {
        let crudo: Crudo = toml::from_str(s).map_err(|e| e.to_string())?;
        Ok(Escena {
            nombre: crudo.nombre.unwrap_or_else(|| "sin nombre".to_string()),
            fondo: crudo.fondo.unwrap_or(Fondo::Color(NEGRO)),
            capas: crudo.capa,
            avisos: Vec::new(),
        })
    }

    pub fn cargar(ruta: &Path) -> Result<Escena, String> {
        let s = std::fs::read_to_string(ruta)
            .map_err(|e| format!("no se pudo leer {}: {e}", ruta.display()))?;
        let mut esc = Escena::desde_str(&s).map_err(|e| format!("{}: {e}", ruta.display()))?;
        if !s.lines().any(|l| l.trim_start().starts_with("nombre")) {
            if let Some(stem) = ruta.file_stem() {
                esc.nombre = stem.to_string_lossy().into_owned();
            }
        }
        Ok(esc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Bloque de spec §7.3. El original usa `;` entre claves de una línea, que
    // no es TOML válido: se separan en líneas.
    const EJEMPLO: &str = r##"
nombre = "Estrellas"
fondo = "#000000"               # color, o degradado: fondo = { de = "#000", a = "#050510", angulo = 90 }

[[capa]]
tipo = "svg"                    # estática, se rasteriza una vez
archivo = "luna.svg"
x = 0.8
y = 0.15
ancho = 0.08 # fracciones de pantalla

[[capa]]
tipo = "estrellas"
cantidad = 400
tamano = [0.6, 1.8]             # px lógicos, radio min-max
color = "#ffffff"
brillo = [0.25, 1.0]
titilan = 0.15                  # fracción de estrellas que titilan
periodo_titileo = [2.0, 6.0]    # segundos
fps = 4                         # lo que esta capa necesita (≤ tope global)
reordenar_cada = 300            # segundos; reubica estrellas con fundido; 0 = nunca
semilla = 0                     # 0 = aleatoria al cargar

[[capa]]
tipo = "onda"
lineas = [ { color = "#22d3ee", grosor = 1.5 }, { color = "#a855f7", grosor = 1.2 } ]
y = 0.83                        # posición vertical del centro de las ondas
amplitud = 0.02                 # fracción de alto de pantalla
longitud = [0.6, 1.4]           # longitudes de onda relativas (se suman 2–3 senos)
velocidad = 0.03                # ciclos por segundo; muy lento
brillo_halo = 0.35              # glow barato: misma línea más gruesa con baja opacidad
fps = 10

[[capa]]
tipo = "polvo"
cantidad = 150
tamano = [0.5, 1.5]
color = "#ffffff"
brillo = [0.2, 0.8]
deriva = [0.002, 0.008]         # fracción de pantalla por segundo
direccion = 200                 # grados
fps = 6
"##;

    #[test]
    fn parsea_ejemplo_spec() {
        let e = Escena::desde_str(EJEMPLO).unwrap();
        assert_eq!(e.nombre, "Estrellas");
        assert_eq!(e.fondo, Fondo::Color(NEGRO));
        let tipos: Vec<&str> = e.capas.iter().map(|c| c.tipo.as_str()).collect();
        assert_eq!(tipos, ["svg", "estrellas", "onda", "polvo"]);
        assert_eq!(e.capas[1].params["cantidad"].as_integer(), Some(400));
        assert!(!e.capas[1].params.contains_key("tipo"));
    }

    #[test]
    fn fondo_degradado() {
        let e = Escena::desde_str(
            "fondo = { de = \"#000\", a = \"#050510\", angulo = 90 }\n",
        )
        .unwrap();
        assert_eq!(
            e.fondo,
            Fondo::Degradado {
                de: NEGRO,
                a: Color { r: 5, g: 5, b: 0x10, a: 255 },
                angulo: 90.0
            }
        );
    }

    #[test]
    fn toml_roto_es_error() {
        let err = Escena::desde_str("nombre = \"a\"\nfondo = = 3\n").unwrap_err();
        assert!(err.contains("line 2"), "{err}");
    }

    #[test]
    fn sin_capas_es_valida() {
        let e = Escena::desde_str("fondo = \"#102030\"\n").unwrap();
        assert!(e.capas.is_empty());
        assert_eq!(e.fondo, Fondo::Color(Color { r: 0x10, g: 0x20, b: 0x30, a: 255 }));
        let vacia = Escena::desde_str("").unwrap();
        assert_eq!(vacia.fondo, Fondo::Color(NEGRO));
    }

    #[test]
    fn nombre_por_defecto_es_el_del_archivo() {
        let dir = std::env::temp_dir().join(format!("lumen-escena-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("mi_escena.toml");
        std::fs::write(&ruta, "fondo = \"#000\"\n").unwrap();
        assert_eq!(Escena::cargar(&ruta).unwrap().nombre, "mi_escena");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
