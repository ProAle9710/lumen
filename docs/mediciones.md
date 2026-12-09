# Mediciones de Lumen

Método: `tools/medir-gpu.sh` (delta de `rc6_residency_ms` de la GPU Intel; CPU y RSS de `lumen`). Portátil del usuario, panel eDP 1920×1080, escritorio vacío.

## 2026-12-09: puerta de riesgo (Task 6)

| Caso | GPU Intel | CPU lumen | RSS |
|---|---|---|---|
| Sin fondo animado (referencia) | 1% | — | — |
| Lumen, escena `parpadeo` (cuadro de 8 px que cambia a 10 fps) | 4% | 0,3% | 37 MB |
| Hanabi con vídeo (medido antes, con ventanas abiertas) | ~50% | — | — |

Criterio de la puerta: GPU ≤ referencia + 4 puntos → **aprobada** (+3). El clon de la ventana en el fondo de GNOME no fuerza a recomponer toda la pantalla de forma costosa; se mantiene la presentación con `winit`+`softbuffer`.

Otras comprobaciones en vivo: el cuadro se ve en el fondo (confirmado por el usuario); la pausa con ventana enfocada detiene el motor (0 despertares); con `kill -9` la extensión relanza el motor en 1 s.
