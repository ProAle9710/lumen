# Capa ASCII (sustituye a la onda)

**Por qué:** al usuario no le gustó la escena «onda» porque no combina con las estrellas y el polvo blancos. Quiere arte ASCII animado (caracteres de PC), como el que ha visto en foros. Dejó en mis manos cómo hacerlo.

## Objetivos
- Soporte de texto en el motor: fuente bitmap 8×8 de dominio público (crate `font8x8`), escala entera y píxeles nítidos (sin antialias).
- Capa nueva `tipo = "ascii"` con dos modos:
  - `campo`: nubes lentas de caracteres. Un ruido de valor suave en 2D (determinista por semilla) avanza con el tiempo; la intensidad de cada celda se convierte en un carácter de la rampa ` .:-=+*#%@`, y las celdas por debajo de un umbral quedan vacías.
  - `lluvia`: columnas en las que una «cabeza» cae a velocidad propia y deja una estela que se apaga en N celdas. Los caracteres de la estela cambian de vez en cuando.
- Blanco por defecto y 10 fps por defecto. Solo se repintan las celdas que cambian.
- Escenas `ascii-campo.toml` y `ascii-lluvia.toml`. La onda queda retirada (docs/escenas-retiradas/).

## Fuera de alcance
- Fuentes TTF, texto libre configurable o colores por carácter.

## Enfoques
1. **Atlas bitmap + rejilla de celdas (elegido):** cada glifo se rasteriza una vez como máscara alfa y se copia a su celda. Es lo más barato en CPU y encaja con el motor de rects sucios.
2. Rasterizar TTF con `fontdue`/`ab_glyph`: más dependencias y antialias que no queremos.
3. SVG con texto vía resvg: lento y sin control por celda.

## Decisiones (mías)
- `font8x8` (BASIC_FONTS, ASCII 0x20–0x7E). `escala` entera de celda (por defecto 2 → celdas de 16×16 px de pantalla, multiplicada por escala_px).
- Estado de la capa = función pura del índice de tick (como estrellas y polvo), para que el render incremental coincida con el completo.
- El brillo por celda se cuantiza (p. ej. 8 niveles) para no repintar por cambios invisibles.
