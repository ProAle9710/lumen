# Progreso de Lumen (fase Linux)

Plan: `docs/superpowers/plans/2026-12-09-lumen-linux.md` · Spec: `docs/superpowers/specs/2026-12-09-lumen-design.md`
Modo: delegación (implementador → verificador → revisor; auditor al cerrar cada bloque).

| Bloque | Tareas | Estado |
|---|---|---|
| A: motor base | 1, 2, 3 | hecho (pendiente auditoría) |
| B: ventana, extensión, puerta de riesgo | 4, 5, 6 | hecho (pendiente auditoría) |
| C: capas, rotación, escenas, opciones | 7, 8, 9 | hecho (pendiente prueba en vivo y auditoría) |
| D: instalación y medición final | 10 | pendiente |

## Registro
- 2026-12-09: plan aprobado; empieza el bloque A.
- 2026-12-09: tareas 1–3 hechas y revisadas (bf0f221, d6df704); contrato de `pintar` cambiado a lienzo del tamaño del recorte.
- 2026-12-09: auditoría del bloque A: cumple, sin críticos. Pendiente antes de Task 7 (después de Task 4, para no chocar con ella):
  1. `escala_px` como parámetro de `Motor::new`/`render_completo` (test escala 0.5).
  2. `num` rechaza NaN/inf; helpers `entero_rango`/`rango2` con límites duros (`cantidad` ≤ 5000).
  3. `verificar_incremental` recibe `fps_max` y hace tick solo en los instantes de `proximo_tick`.
  4. Tick a pantalla completa sin scratch (RSS); en el fundido, el motor saliente queda como marco congelado.
  Más adelante: defaults de HOME fuera del core (Windows), avisar de params desconocidos, límite de 1 MB en archivos de escena/config.
- 2026-12-09: Task 4 hecha (28fed04). Prueba manual real: ventana, socket (`pausa`/`sigue` → ok, basura → `orden desconocida`), socket borrado al salir. CPU ~0 (8 ticks de CPU en total), ~4 despertares/s con `parpadeo` a 1 s: sin bucle activo. **RSS 46 MB: por encima del objetivo de 40 MB**, revisar tras el punto 4 de la auditoría.
  Revisión Task 4 pendiente de aplicar (después de las correcciones de core, que tocan ventana.rs/render_cli.rs): socket con un hilo por conexión y timeout de escritura; no robar el socket de una instancia viva; permisos 0600; `try_from_secs_f64` + `checked_add`; render_cli `forzar_completo` al inicio y tope de ticks; reutilizar Vec por cuadro; reintento si el tamaño del buffer no coincide; errores de creación → código de salida ≠ 0; `siguiente`/`recarga` → "no implementado"; `ScaleFactorChanged`.
- 2026-12-09: correcciones de auditoría A (f0cd8df) y de revisión de Task 4 (507da58). Desglose de RSS medido por el implementador: 38,4 MB = 2 buffers wl_shm (16,2) + base y marco del motor (16,2) + binario (5) + heap (1). Los 46 MB de la prueba manual serían un tercer buffer retenido por el compositor. Optimización posible más adelante: no duplicar base y marco cuando el fondo es de color liso sin capas estáticas (−8 MB).
- 2026-12-09: Hanabi desinstalado por petición del usuario. **Durante las pruebas, Lumen se ejecuta siempre, sin importar el modo de energía ni si hay un juego** (petición del usuario). `live-wallpaper-auto` sigue apuntando al UUID de Hanabi (no toca Lumen); la integración con ahorro y juegos queda para Task 10, y no se activa hasta que el usuario lo pida.
- 2026-12-09: Task 5 corregida (81a9104) e instalada en vivo (binario, extensión, escena de prueba `~/.local/share/lumen/prueba/parpadeo.toml`, config apuntando ahí); `lumen@darkware` añadida a enabled-extensions. Falta: que el usuario reinicie sesión (cuando termine de jugar) para la prueba en vivo y la puerta de riesgo (Task 6).
- 2026-12-09: prueba en vivo OK tras quitar `hanabi-extension` de `enabled-extensions` (la guarda de Lumen lo detectaba). **Puerta de riesgo aprobada: 4% GPU con Lumen frente a 1% sin fondo**, CPU 0,3%, RSS 37 MB (docs/mediciones.md). Pendiente de confirmar con el usuario: que `lumen-renderer` no salga en Alt-Tab, la vista general ni el dock.
- 2026-12-09: auditoría del bloque B: cerrar sí, sin críticos. Corregir antes de Task 8/9:
  1. `session-modes` user+unlock-dialog y pausar con pantalla bloqueada (evita matar y relanzar el motor en cada bloqueo).
  2. Cambio de monitor o resolución: reiniciar el motor o enviarle el nuevo tamaño (junto con Task 8); usar el monitor principal real.
  3. Rutas de config: motor y extensión con `XDG_CONFIG_HOME` y `~/.config` como alternativa.
  4. Extensión: `Gio.FileMonitor` sobre config.toml para que las opciones de Task 9 tengan efecto en caliente.
  Más adelante: toml.js lee solo archivos normales ≤ 64 KB; reintentos del socket con espera creciente; `WaitUntil` corto si queda un cuadro pendiente; tope de 8 conexiones; pausar con la pantalla apagada (power-save-mode); ignorar Hanabi si `lookup()` es null; RSS sin duplicar base y marco; volver a medir con capas a pantalla completa.
  **Duda abierta con el usuario:** `lumen-renderer` sale en Alt-Tab, la vista general y el dock; el usuario dijo que le gusta que «salga en todos lados». Falta aclarar si se refería al fondo o a la entrada de la ventana. No tocar la ocultación hasta que responda.
- 2026-12-09: **decisión del usuario**: no ocultar `lumen-renderer` (que salga en Alt-Tab, la vista general y el dock) y pausar solo cuando el fondo no se ve (pantalla completa o maximizada, pantalla bloqueada). `pausar_con_foco = false` por defecto; ya aplicado en su config en vivo. Spec §12.
- 2026-12-09: extensión b16215a (sin ocultación, pausa solo si no se ve, session-modes, FileMonitor de config) copiada a ~/.local; el código JS nuevo se carga en el próximo inicio de sesión. Pendiente prueba en vivo de esos puntos.
- 2026-12-09: Task 7 hecha (62b26f9 + 7571db3). Se quitó el escalonado (el polvo saltaba cada ~1,2 s) subiendo el tope a 256 zonas por tick. 1920×1080: estrellas 0,15% de pantalla sucia por tick y 0,23 ms/tick; onda 5,0% y 0,80 ms; polvo 2,4% y 0,58 ms. Semilla aleatoria fija por arranque (redimensionar conserva el cielo). En curso: revisión de Task 7 y Task 8 (rotador, vigilante, `--monitor WxH` / orden `tamano`).
- 2026-12-09: Task 7: correcciones de revisión (8a209e3): lectura limitada `leer_limitado`, rutas SVG sin `..` ni absolutas, SVG sin filtros, ≤ 10k nodos y ≤ 64 grupos aislados, sprites reutilizados, rejilla en polvo, onda exacta por sprite de banda. Task 8 hecha (875471a): rotador con fundido de búfer único, vigilante notify, `--monitor WxH` / `tamano WxH`. RSS 39,3 MB en reposo y 47,5 MB durante el fundido de 1,5 s (aceptado; el objetivo de 40 MB era orientativo). En curso: revisión de Task 8 y Task 9 (escenas, prefs, tamaño de monitor en la extensión).
- 2026-12-09: Task 8 corregida (c491bfd: fundido exacto mezclado al presentar, config rota no se aplica, recarga sin cortes, `siguiente` en pausa). Task 9 hecha (8fc6252: escenas, prefs.js, `--monitor` y `tamano`). 71 tests en verde. Desplegado en ~/.local: binario, extensión con prefs, escenas en ~/.local/share/lumen/escenas; config apuntando ahí con rotar_cada = 10. Falta: que el usuario reinicie sesión para la prueba en vivo; luego el auditor del bloque C y Task 10 (install.sh y medición final). Pendiente menor: `_orden` comparte cancellable y timeout entre `tamano` y `pausa` en extension.js.
