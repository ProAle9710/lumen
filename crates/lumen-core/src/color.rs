use serde::{de, Deserialize, Deserializer};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl FromStr for Color {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let err = || format!("color inválido: \"{s}\" (usa #rgb, #rrggbb o #rrggbbaa)");
        let h = s.trim().strip_prefix('#').ok_or_else(err)?;
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(err());
        }
        let par = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_err(|_| err());
        let dig = |i: usize| {
            u8::from_str_radix(&h[i..i + 1], 16)
                .map(|v| v * 17)
                .map_err(|_| err())
        };
        match h.len() {
            3 => Ok(Color {
                r: dig(0)?,
                g: dig(1)?,
                b: dig(2)?,
                a: 255,
            }),
            6 => Ok(Color {
                r: par(0)?,
                g: par(2)?,
                b: par(4)?,
                a: 255,
            }),
            8 => Ok(Color {
                r: par(0)?,
                g: par(2)?,
                b: par(4)?,
                a: par(6)?,
            }),
            _ => Err(err()),
        }
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_formatos() {
        assert_eq!(
            "#fff".parse::<Color>().unwrap(),
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255
            }
        );
        assert_eq!(
            "#22d3ee".parse::<Color>().unwrap(),
            Color {
                r: 0x22,
                g: 0xd3,
                b: 0xee,
                a: 255
            }
        );
        assert_eq!(
            "#22d3ee80".parse::<Color>().unwrap(),
            Color {
                r: 0x22,
                g: 0xd3,
                b: 0xee,
                a: 0x80
            }
        );
        assert!("rojo".parse::<Color>().is_err());
        assert!("#12".parse::<Color>().is_err());
        assert!("#ggg".parse::<Color>().is_err());
    }
}
