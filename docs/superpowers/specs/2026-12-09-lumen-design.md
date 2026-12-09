# Lumen: fondo de pantalla animado nativo y ligero

Fecha: 2026-12-09 · Estado: borrador para aprobación
Nombre: **Lumen** (elegido por el usuario).

## 1. Intención y porqué

El usuario tiene hoy un fondo animado con Hanabi (extensión de GNOME que reproduce vídeo). Tiene tres vídeos AMOLED (`~/Videos/Wallpapers/amoled-{estrellas,onda,polvo}.mp4`, 1920×1080 a 30 fps): fondo negro con pocos elementos pequeños (puntos que titilan o se desplazan, y dos líneas de onda en la parte baja).

Medido en su laptop: con Hanabi la GPU Intel integrada está ~50% ocupada; sin él, ~14%. El coste no está en decodificar el vídeo. Está en que `gnome-shell` recompone la pantalla en cada fotograma, a 144 Hz, aunque visualmente casi nada cambie. En el vídeo de estrellas el cambio que importa podría ocurrir cada varios minutos.

Quiere **una app propia, nativa, en Rust, sin WebView**, que dibuje esas escenas con el mínimo trabajo posible:
- en su PC Linux (Fedora 45, GNOME 51, Wayland) como extensión de GNOME;
- más adelante, empaquetada como **`.msi` para Windows**, para un amigo.

## 2. Objetivos

1. **Eficiencia como requisito principal.** Dibujar solo lo que cambia y solo cuando cambia, con un tope de fotogramas por segundo configurable (por defecto 10). Si en un tick nada cambió, no se dibuja ni se entrega nada al compositor.
2. **Formato de escena propio**: escenas procedurales descritas en archivos de texto dentro de una **carpeta configurable** desde las opciones de la app. Las escenas pueden incluir capas SVG **estáticas** (arte de fondo, siluetas) que se rasterizan una sola vez.
3. **Tres escenas iniciales**, creadas por Claude, que recreen el estilo de los vídeos: `estrellas`, `onda`, `polvo`.
4. **Rotación de escenas** cada N minutos (configurable), con fundido corto.
5. **Pausa automática** cuando no se ve el fondo: ventana enfocada (opción, como `pause-on-focus` de Hanabi), ventana maximizada o a pantalla completa.
6. **Linux**: extensión de GNOME con pantalla de opciones en la app Extensiones.
7. **Windows (fase siguiente, no en esta)**: el mismo motor detrás de los iconos del escritorio, con icono en la bandeja para las opciones, instalable con `.msi` e inicio automático.
8. **Arquitectura multimonitor** (una salida por monitor); en v1 solo se pinta el monitor principal.

## 3. No-objetivos (v1)

- Reproducir SVG animados arbitrarios (SMIL, CSS, scripts). Las capas SVG son solo estáticas; la animación la dan las capas procedurales del formato propio.
- Vídeo, GIF, HTML o cualquier WebView.
- Pintar en varios monitores a la vez (la estructura lo permite; se activa más adelante).
- Editor visual de escenas.
- macOS, X11 puro, otros escritorios Linux.

## 4. Anti-objetivos (fallaría aunque "funcione")

- Usar más GPU que Hanabi con `pause-on-focus` en el mismo caso de uso. La meta es quedar claramente por debajo, cerca del ~14% de reposo.
- Arrancar un contexto GPU propio (OpenGL/Vulkan/wgpu) solo para dibujar puntos.
- Memoria residente desproporcionada (meta orientativa: < 40 MB por monitor a 1080p).
- Romper la sesión de GNOME si el motor se cae: la extensión debe seguir siendo segura y el fondo normal debe verse.

## 5. Restricciones

- Lenguaje: **Rust** (toolchain instalada: rustc 1.100.1). Sin WebView.
- GNOME 51 en Wayland: una app no puede ponerse sola como fondo; hace falta la extensión. Ojo: GNOME 51 eliminó `Shell.GLSLEffect` (Hanabi tuvo que parchearse).
- Windows no se puede probar en esta máquina; ver §9.
- Pantalla del usuario: panel interno eDP a 1920×1080 (144/60 Hz según perfil de energía).

## 6. Enfoques considerados

| Enfoque | Qué ofrece | Por qué no / sí |
|---|---|---|
| WebView (WebKitGTK / WebView2) con un reproductor JS que limita fps | Cualquier SVG animado | **Descartado por el usuario**: quiere nativo y más eficiente. |
| Rust + subconjunto SMIL interpretado por nosotros | SVG estándar, visibles también en navegadores | Se le ofreció; **prefirió formato propio**. |
| Modificar Hanabi para SVG | Rápido en Linux | Sin camino a Windows; código pensado para vídeo. |
| **Rust nativo + formato de escena propio + render CPU por regiones** | Máxima eficiencia, motor común Linux/Windows | **Elegido.** |

## 7. Diseño

### 7.1 Piezas

```
lumen/                      (repo: ~/Documents/DarkWare/lumen)
├─ crates/lumen-core        escena, capas, temporización, render por regiones (sin E/S de ventana)
├─ crates/lumen             binario: ventana + bucle + control + config (Linux y Windows)
├─ gnome-extension/        lumen@darkware (GJS): coloca la ventana como fondo, pausa, opciones
├─ escenas/                estrellas.toml, onda.toml, polvo.toml (+ SVG si alguna los usa)
└─ packaging/windows/      definición del MSI
```

### 7.2 Render (decisión de Claude)

- **CPU con `tiny-skia`**; las capas SVG estáticas se rasterizan con **`resvg`** una vez, al cargar la escena o al cambiar el tamaño.
- **Presentación con `softbuffer` sobre `winit`**: en Wayland entrega buffers de memoria compartida (`wl_shm`), y en Windows usa GDI. El proceso no crea ningún contexto GPU; la GPU solo compone lo que entregamos.
- **Imagen base**: al cargar la escena se pinta una vez el fondo (color, degradado, capas SVG) en un pixmap base.
- **Regiones sucias (damage)**: en cada tick, cada capa animada informa qué rectángulos cambian. Solo se restauran esos rectángulos desde la base, se redibujan los elementos que caen en ellos y se presenta con `present_with_damage`. Si la lista está vacía, no se presenta nada.
- **Bucle**: sin `ControlFlow::Poll`; se usa `WaitUntil(siguiente_tick)`. El siguiente tick es el mínimo entre (a) lo que pide cada capa (una capa puede querer 4 fps aunque el tope sea 10) y (b) el tope global. Una escena completamente quieta duerme hasta el próximo cambio programado (rotación o reordenación de estrellas).

### 7.3 Formato de escena

Un archivo `.toml` por escena dentro de la carpeta configurada. Las rutas a SVG son relativas a esa carpeta. Coordenadas y tamaños en **fracciones de la pantalla (0–1)** o en **píxeles lógicos**, según el campo, para que la escena se adapte a cualquier resolución.

```toml
nombre = "Estrellas"
fondo = "#000000"               # color, o degradado: fondo = { de = "#000", a = "#050510", angulo = 90 }

[[capa]]
tipo = "svg"                    # estática, se rasteriza una vez
archivo = "luna.svg"
x = 0.8                         # fracciones de pantalla
y = 0.15
ancho = 0.08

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
vaiven = [2.0, 6.0]             # opcional: amplitud (px) del vaivén perpendicular
periodo_vaiven = [6.0, 14.0]    # opcional: periodo (s) del vaivén
fps = 6
```

Reglas:
- Tipos de capa v1: `svg`, `estrellas`, `onda`, `polvo`. Un tipo desconocido se ignora con un aviso en el log; la escena sigue funcionando.
- Las capas se pintan en el orden del archivo.
- Una escena inválida (TOML roto, SVG que no existe) se salta y se registra; si no queda ninguna válida, se muestra fondo negro y se avisa.

### 7.4 Rotación y transiciones

- Las escenas de la carpeta se recorren en orden alfabético (opción: aleatorio). Se cambia cada `rotar_cada` minutos (0 = nunca).
- **Fundido** entre escenas: duración por defecto 1,5 s, al tope de fps. Es el único momento en que se redibuja la pantalla entera.
- La carpeta se vigila: añadir, quitar o editar archivos recarga la lista. Si se edita la escena actual, se recarga en el acto (útil al diseñar escenas).

### 7.5 Configuración

Un archivo único `config.toml`:
- Linux: `~/.config/lumen/config.toml`
- Windows: `%APPDATA%\Lumen\config.toml`

```toml
carpeta = "~/Pictures/Lumen"     # escenas; por defecto la carpeta de ejemplo instalada
fps_max = 10
rotar_cada = 10                 # minutos
orden = "alfabetico"            # o "aleatorio"
pausar_con_foco = false        # decisión del usuario: solo pausar si el fondo no se ve
pausar_maximizada = true
escala = 1.0                    # factor de render (0.5 = media resolución, escalada)
[monitores]                     # reservado para v2 (por monitor: escena/carpeta propia)
```

El motor relee el archivo cuando cambia. Valores fuera de rango se ajustan al límite y se avisa en el log.

### 7.6 Linux: extensión de GNOME `lumen@darkware`

Mismo mecanismo probado por Hanabi (ver `~/.local/share/gnome-shell/extensions/hanabi-extension@jeffshee.github.io/extension.js`):
- La extensión lanza el binario `lumen` con `Gio.Subprocess` y lo relanza si muere, con espera creciente y un máximo de intentos.
- El motor abre una ventana normal con un título reconocible (`lumen-renderer`). La extensión la encuentra, la oculta (minimizada, fuera de Alt-Tab, del overview y de la barra de tareas) y muestra un `Clutter.Clone` de su actor dentro del fondo de escritorio, por monitor.
- Al deshabilitar la extensión: se para el motor y se restaura todo. El fondo normal de GNOME vuelve a verse.
- **Pausa**: la extensión sabe qué ventanas hay, cuál tiene foco y si alguna está maximizada o a pantalla completa en el monitor. Con eso envía `pausa` / `sigue` al motor por un socket Unix (`$XDG_RUNTIME_DIR/lumen.sock`, protocolo de una línea de texto por orden: `pausa`, `sigue`, `siguiente`, `recarga`). En pausa el motor no programa ticks.
- **Opciones** (`prefs.js`, Adwaita): carpeta de escenas (selector), fps máximo, minutos de rotación, orden, pausas, escala y botón "siguiente escena". Escribe `config.toml` (formato plano clave = valor, sin tablas salvo `[monitores]`, que la UI no toca).
- Compatibilidad con lo existente: el servicio `live-wallpaper-auto` del usuario desactiva Hanabi en ahorro de energía y en juegos. Lumen y Hanabi no deben estar activos a la vez; integrar Lumen en ese servicio queda para después de v1 (ver §10).

### 7.7 Windows

- Mismo binario `lumen` compilado para `x86_64-pc-windows-msvc` (o `-gnu`, a elección del implementador).
- **Detrás de los iconos**: técnica estándar de "WorkerW": enviar `0x052C` a `Progman`, buscar el `WorkerW` creado y hacer `SetParent` de nuestra ventana a él, cubriendo el monitor principal.
- **Pausa**: `SetWinEventHook` (cambio de ventana en primer plano / ubicación) para detectar ventana con foco, maximizada o a pantalla completa en el monitor.
- **Bandeja** (`tray-icon`): Siguiente escena, Pausar/Seguir, Elegir carpeta… (diálogo nativo con `rfd`), Fps (5/10/15/30), Rotar cada (off/5/10/30 min), Abrir carpeta de escenas, Salir.
- **MSI**: instala en `Program Files\Lumen`, copia las escenas de ejemplo, añade inicio automático (clave `Run` del usuario) y desinstala limpio. Herramienta: `cargo-wix` en Windows/CI, o `wixl` (msitools) desde Linux si alcanza; decide el implementador.

### 7.8 Multimonitor (preparado, no activo)

`lumen-core` modela una **Salida** (tamaño, escala, escena, estado de animación) y el binario mantiene una lista de salidas. En v1 la lista tiene solo el monitor principal. En v2: una ventana y una salida por monitor, con la misma escena sincronizada o una propia según `[monitores]`.

## 8. Pruebas y medición

- **Unitarias (lumen-core)**: carga de escenas y errores; temporización (siguiente tick, capas a distintos fps, escena quieta que duerme); cálculo de regiones sucias (que las regiones cubran todo píxel que cambió y no mucho más); determinismo con `semilla` fija.
- **Modo sin ventana**: `lumen --render escena.toml --segundos 10 --salida dir/` escribe PNG de fotogramas y un resumen (fotogramas presentados, píxeles sucios por fotograma, tiempo de render). Sirve para revisar las escenas a ojo y para pruebas de regresión con imágenes de referencia.
- **Medición en la máquina real** (criterio de aceptación de eficiencia), 60 s por caso, con el método ya usado (delta de `rc6_residency_ms` en `/sys/class/drm/card1/gt/gt0/`) y CPU/RSS del proceso:
  - sin fondo animado (referencia), Hanabi con `estrellas.mp4` y Lumen con `estrellas.toml`;
  - ídem con `onda` y `polvo`.
- **Windows**: compilación cruzada y MSI generados en CI o localmente; prueba real en una VM de Windows si hay, o la hace el amigo con una lista de comprobación.

## 9. Riesgos conocidos

1. **¿Mutter repinta solo la región sucia de un `Clutter.Clone`?** Si el clon invalida su área completa con cada commit, aunque dibujemos pocos píxeles el compositor recompone toda la pantalla en cada tick. El ahorro seguiría siendo grande (10 fps frente a 30–144), pero menor. **Hay que medirlo pronto** (prototipo mínimo: ventana que cambia un píxel a 10 fps, clonada al fondo). Si falla, alternativa: que la extensión muestre los píxeles del motor en un actor propio (memoria compartida + `Clutter.Image` / `St.ImageContent` con actualización por regiones).
2. **Windows sin probar aquí**; WorkerW cambia entre versiones (Win 10 / 11 24H2+).
3. **Glow de la onda** en CPU: se hace con trazos extra semitransparentes en vez de desenfoque real, para no pagar un blur por fotograma.

## 10. Decisiones tomadas tras la revisión (decisiones de Claude, corregibles)

- **Criterio de aprobado de eficiencia**: se mide con el escritorio vacío (fondo visible, sin ventanas encima), que es el único caso en que el fondo se anima; con ventana enfocada está en pausa. Aprobado si con `estrellas` la GPU Intel queda **≤ 20% ocupada** en promedio de 60 s (Hanabi ~50%, sin fondo ~14%) y el motor usa **< 2% de una CPU**. `onda` y `polvo` deben quedar ≤ 25%.
- **El riesgo 9.1 va primero**: la fase 0 del plan es un prototipo mínimo (ventana `winit`+`softbuffer` que cambia unos píxeles a 10 fps, clonada al fondo por una extensión mínima). Si con eso la GPU supera el 20%, la capa de presentación de Linux cambia a la alternativa (memoria compartida + actor propio en la extensión) antes de construir lo demás.
- **Windows queda fuera de esta fase (decisión del usuario, 2026-12-09)**: por ahora no se prueba en Windows. Esta fase entrega solo Linux (motor, extensión, escenas, medición). La sección 7.7 queda como diseño para la fase siguiente. Para no cerrar esa puerta, `lumen-core` no depende de nada específico de Linux, y lo propio de cada plataforma (ventana, socket de control, rutas) va detrás de módulos `cfg(target_os)` en el binario.
- **Instalación en Linux**: solo local, sin extensions.gnome.org (que no admite binarios). Un `install.sh` compila en release y copia el binario a `~/.local/bin/lumen`, la extensión a `~/.local/share/gnome-shell/extensions/lumen@darkware/` y las escenas de ejemplo a `~/.local/share/lumen/escenas/`, que es el valor por defecto de `carpeta`. La extensión busca el binario en `~/.local/bin/lumen` (ruta configurable en `config.toml` con `binario = ...`).
- **Convivencia con Hanabi**: al instalar Lumen se desactiva Hanabi, y `live-wallpaper-auto` pasa a gestionar Lumen en lugar de Hanabi (apagarlo en ahorro de energía y juegos). Si al activarse la extensión de Lumen detecta Hanabi activo, lo avisa en el log y no arranca el motor.
- **`escala` < 1**: el motor entrega un buffer más pequeño y lo estira el compositor (escala del actor en GNOME, `StretchBlt` en Windows). El motor nunca escala por su cuenta.

## 11. Lo que queda para quien construya (y para después de v1)

- Elección exacta de crates (versiones, `notify` para vigilar la carpeta, etc.) y estructura interna de `lumen-core`.
- Ajuste fino de los parámetros de las tres escenas comparando con los vídeos (fotogramas de referencia: se pueden extraer con `ffmpeg -ss 2 -i … -frames:v 1`).
- Después de v1: multimonitor activo; integrar Lumen en `live-wallpaper-auto` (apagar en ahorro de energía y juegos), en lugar de Hanabi; más tipos de capa.

## 12. Cambios del usuario tras la prueba en vivo (2026-12-09)

- ~~**La ventana del motor no se oculta**~~ *(revertido el mismo día: salía como «Unknown» en el dock; el usuario pidió ocultarla del todo. Se restauran los overrides de ocultación)*: el usuario quiere que `lumen-renderer` aparezca en Alt-Tab, la vista general y el dock, y que el fondo animado se vea en todas partes. Se quitan los overrides de ocultación de la extensión.
- **Pausa solo cuando el fondo no se ve**: `pausar_con_foco = false` por defecto. Se pausa cuando una ventana cubre el monitor (pantalla completa, maximizada o sin bordes a pantalla completa) o con la pantalla bloqueada. En la vista general y en el cajón de apps el fondo sigue animado.
