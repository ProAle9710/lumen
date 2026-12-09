# Colección de escenas ASCII

**Por qué:** al usuario le gustó el estilo ASCII y quiere solo escenas ASCII: al menos 15, con el Juego de la Vida y patrones de ese tipo. No le gustó la lluvia tipo Matrix. Retiradas: onda, lluvia, estrellas y polvo (están en docs/escenas-retiradas/). El cómo lo decidí yo.

## Escenas (16)
| Archivo | Modo | Parámetros clave |
|---|---|---|
| ascii-vida.toml | vida | reglas = "B3/S23" (Conway) |
| ascii-highlife.toml | vida | "B36/S23" |
| ascii-dia-noche.toml | vida | "B3678/S34678" |
| ascii-laberinto-vida.toml | vida | "B3/S12345" |
| ascii-diamoeba.toml | vida | "B35678/S5678" |
| ascii-cerebro.toml | cerebro | Brian's Brain |
| ascii-hormiga.toml | hormiga | varias hormigas de Langton |
| ascii-regla30.toml | elemental | regla = 30, avanza hacia arriba |
| ascii-regla110.toml | elemental | regla = 110 |
| ascii-ciclico.toml | ciclico | autómata cíclico de N estados (espirales) |
| ascii-reaccion.toml | reaccion | Gray-Scott, rampa de caracteres |
| ascii-campo.toml | campo | (existente) |
| ascii-plasma.toml | plasma | suma de senos clásica → rampa |
| ascii-interferencia.toml | interferencia | ondas circulares desde 2–4 fuentes que se mueven |
| ascii-toro.toml | toro | toro 3D girando, sombreado con rampa |
| ascii-laberinto.toml | laberinto | se genera (backtracker), se queda un rato y vuelve a empezar |

## Reglas comunes
- Blanco sobre negro, fuente font8x8, escala 2 por defecto y fps 10 (los autómatas, 8–12 generaciones/s).
- Tenues: es un fondo. Brillo máximo ≈ 0.6 y estelas apagándose en varios niveles.
- Autómatas: estela al morir (célula muerta reciente → carácter tenue que se apaga). Se reinician con siembra aleatoria si se estancan (población casi constante o estado repetido en una ventana corta) o pasadas N generaciones.
- Determinismo: con estado. Avanzan una generación por tick; si el tick salta (tras una pausa), avanzan como mucho unas pocas generaciones, nunca miles. Incremental == completo para la misma secuencia de ticks.
- Solo se repintan las celdas que cambian.

## Arquitectura (decisión mía)
- `capa/ascii/` como módulo: `mod.rs` (parámetros comunes, rejilla de celdas (char, nivel), diff → rects sucios, pintado con `texto::Atlas`), y un archivo por modo que implementa un trait `Generador`.
- La lluvia sigue como modo (sin escena).
