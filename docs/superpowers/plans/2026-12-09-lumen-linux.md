# Lumen (fase Linux) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Fondo de pantalla animado nativo en Rust para GNOME 51/Wayland que dibuja escenas procedurales propias redibujando solo las regiones que cambian.

**Architecture:** `lumen-core` (biblioteca pura: escenas, capas, reloj, lienzo con regiones sucias, rotación) + binario `lumen` (ventana `winit`+`softbuffer`, socket de control, vigilancia de config/carpeta, modo `render` sin ventana) + extensión GJS `lumen@darkware` que lanza el binario, oculta su ventana y la muestra clonada en el fondo, y la pausa según foco/maximizado.

**Tech Stack:** Rust stable (1.100), `tiny-skia` 0.12, `resvg` 0.51 (`usvg`), `winit` 0.30 (no la beta 0.31), `softbuffer` 0.4, `serde`+`toml`, `notify`, `png` (vía tiny-skia); GJS para GNOME Shell 51 (Clutter/Meta/St/Adw).

**Spec:** `docs/superpowers/specs/2026-12-09-lumen-design.md`

## Global Constraints

- Sin WebView ni contexto GPU propio (nada de OpenGL/Vulkan/wgpu en el proceso `lumen`): render CPU con `tiny-skia`, presentación con `softbuffer`.
- Windows fuera de esta fase; `lumen-core` no usa nada específico de Linux. Lo de plataforma va en el binario tras `#[cfg(target_os = "linux")]`.
- Rutas: binario `~/.local/bin/lumen`; extensión `~/.local/share/gnome-shell/extensions/lumen@darkware/`; escenas de ejemplo `~/.local/share/lumen/escenas/`; config `~/.config/lumen/config.toml`; socket `$XDG_RUNTIME_DIR/lumen.sock`; título de ventana `lumen-renderer`.
- Config por defecto: `carpeta = "~/.local/share/lumen/escenas"`, `fps_max = 10`, `rotar_cada = 10` (min, 0 = nunca), `orden = "alfabetico"` (`"aleatorio"`), `pausar_con_foco = false` (decisión del usuario, 2026-12-09), `pausar_maximizada = true`, `escala = 1.0`, `binario = "~/.local/bin/lumen"`. Rangos: `fps_max` 1–60, `rotar_cada` 0–1440, `escala` 0.25–1.0; fuera de rango se ajusta y se avisa en el log.
- Fundido entre escenas: 1,5 s al `fps_max`.
- Escena: claves y tipos de capa exactamente como en spec §7.3 (`nombre`, `fondo`, `[[capa]]` con `tipo` ∈ {`svg`,`estrellas`,`onda`,`polvo`}). Tipo desconocido → se ignora con aviso.
- Si nada cambió en un tick: no se presenta nada. Sin `ControlFlow::Poll`.
- GNOME 51: no existe `Shell.GLSLEffect`; no usarlo.
- La extensión no arranca el motor si Hanabi (`hanabi-extension@jeffshee.github.io`) está activo; lo dice en el log.
- Aceptación (escritorio vacío, 60 s, delta de `rc6_residency_ms`): `estrellas` ≤ 20% GPU Intel ocupada, `onda` y `polvo` ≤ 25%; proceso `lumen` < 2% de una CPU y RSS < 40 MB a 1920×1080.
- Textos para el usuario (log, opciones) en español.

## Review Focus

1. **Cambio de tamaño o escala en caliente** (otra resolución, `escala` editada): el resultado debe ser idéntico a arrancar de cero con ese tamaño. Test en Task 3 (`redimensionar_igual_a_nuevo`).
2. **Carpeta vacía, inexistente o sin escenas válidas**: fondo negro, aviso en el log, sin pánico; aparece la escena en cuanto se añade un archivo válido. Tests en Task 8.
3. **Escena editada con un error a medio guardar**: se sigue mostrando la última versión válida. Test en Task 8 (`recarga_invalida_conserva_anterior`).
4. **Saltos grandes de tiempo** (suspensión, pausa larga): un solo tick, sin intentar ponerse al día fotograma a fotograma. Test en Task 3 (`salto_de_tiempo_un_solo_tick`).
5. **El motor muere o no arranca**: la extensión lo relanza con espera creciente (1, 2, 4… hasta 60 s, máximo 5 intentos seguidos), y mientras tanto se ve el fondo normal de GNOME. Implementado en Task 5, verificado en Task 10 Step 4.

---

## File Structure

```
Cargo.toml                         workspace
crates/lumen-core/src/
  lib.rs                           re-exports
  geom.rs                          Rect, fusionar()
  color.rs                         Color (parseo "#rrggbb[aa]")
  config.rs                        Config, Config::cargar/desde_str, defaults, clamps
  escena.rs                        Escena, Fondo, CapaDef (serde), Escena::desde_str
  capa/mod.rs                      trait Capa, Contexto, construir_capa()
  capa/parpadeo.rs                 capa de prueba "parpadeo" (cuadrado que alterna)
  capa/estrellas.rs  capa/onda.rs  capa/polvo.rs  capa/svg.rs
  motor.rs                         Motor: base, marco, tick(), proximo_tick(), redimensionar()
  rotador.rs                       Rotador: lista de escenas, rotación, fundido, recarga
crates/lumen-core/tests/
  incremental.rs                   propiedad: render incremental == render completo
crates/lumen/src/
  main.rs                          subcomandos: (sin args) ventana | render
  render_cli.rs                    modo sin ventana → PNG + resumen.json
  ventana.rs                       winit+softbuffer, bucle WaitUntil, presentación con damage
  control.rs                       socket Unix, órdenes de texto
  vigilante.rs                     notify sobre config.toml y carpeta
gnome-extension/lumen@darkware/
  metadata.json extension.js prefs.js toml.js
escenas/estrellas.toml onda.toml polvo.toml
tools/medir-gpu.sh
install.sh
```

---

### Task 1: Workspace, geometría, color y config

**Files:**
- Create: `Cargo.toml`, `crates/lumen-core/Cargo.toml`, `crates/lumen-core/src/{lib,geom,color,config}.rs`, `.gitignore` (`/target`)

**Interfaces:**
- Produces:
  - `pub struct Rect { pub x: i32, pub y: i32, pub w: u32, pub h: u32 }` con `fn union(&self,&Rect)->Rect`, `fn interseca(&self,&Rect)->Option<Rect>`, `fn recortar(&self, ancho:u32, alto:u32)->Option<Rect>`, `fn area(&self)->u64`.
  - `pub fn fusionar(rects: Vec<Rect>, max: usize) -> Vec<Rect>`: une solapados/adyacentes; si quedan más de `max`, agrupa por celdas de una rejilla hasta ≤ `max`. El resultado cubre todo píxel de la entrada.
  - `pub struct Color { pub r: u8, pub g: u8, pub b: u8, pub a: u8 }`, `impl FromStr` (`#rgb`, `#rrggbb`, `#rrggbbaa`), `impl Deserialize` vía string.
  - `pub struct Config { carpeta: PathBuf, fps_max: u32, rotar_cada: u32, orden: Orden, pausar_con_foco: bool, pausar_maximizada: bool, escala: f32, binario: PathBuf }` (campos `pub`), `pub enum Orden { Alfabetico, Aleatorio }`, `Config::default()`, `Config::desde_str(&str) -> (Config, Vec<String>)` (avisos), `Config::cargar(&Path) -> (Config, Vec<String>)` (archivo ausente = defaults sin error). `~` se expande con `$HOME`. Claves desconocidas se ignoran (la tabla `[monitores]` también).

- [ ] **Step 1: Tests** en cada módulo (`#[cfg(test)]`):
  - `fusionar_cubre_entrada`: 200 rects aleatorios (semilla fija), `max=16` → `len ≤ 16` y todo píxel de entrada está en alguna salida.
  - `fusionar_no_infla_sin_necesidad`: dos rects disjuntos lejanos con `max=16` → salen los dos tal cual.
  - `color_formatos`: `"#fff"`, `"#22d3ee"`, `"#22d3ee80"` → valores esperados; `"rojo"` → error.
  - `config_defaults`: `desde_str("")` == `Config::default()` con los valores de Global Constraints, sin avisos.
  - `config_clamps`: `fps_max = 500`, `escala = 0.1`, `rotar_cada = 99999` → 60, 0.25, 1440 y 3 avisos.
  - `config_tolera_monitores`: con `[monitores]` y una clave desconocida → sin error.
- [ ] **Step 2:** `cargo test -p lumen-core` → FAIL (no compila).
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** `cargo test -p lumen-core` → PASS; `cargo clippy -p lumen-core -- -D warnings` limpio.
- [ ] **Step 5:** Commit `feat(core): geometría, color y config`.

### Task 2: Formato de escena

**Files:**
- Create: `crates/lumen-core/src/escena.rs`

**Interfaces:**
- Consumes: `Color` (Task 1).
- Produces:
  - `pub enum Fondo { Color(Color), Degradado { de: Color, a: Color, angulo: f32 } }` (TOML: string o tabla `{ de, a, angulo }`).
  - `pub struct Escena { pub nombre: String, pub fondo: Fondo, pub capas: Vec<CapaDef>, pub avisos: Vec<String> }`.
  - `pub struct CapaDef { pub tipo: String, pub params: toml::Table }`: cada capa interpreta sus params en su constructor (Task 3+), así un tipo desconocido no rompe el parseo.
  - `Escena::desde_str(&str) -> Result<Escena, String>`, `Escena::cargar(&Path) -> Result<Escena, String>`. `nombre` por defecto = nombre del archivo sin extensión; `fondo` por defecto `#000000`.

- [ ] **Step 1: Tests:** `parsea_ejemplo_spec` (el bloque TOML de spec §7.3 completo → 4 capas, tipos en orden, fondo `#000000`); `fondo_degradado`; `toml_roto_es_error` (mensaje incluye la línea); `sin_capas_es_valida` (solo fondo).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(core): formato de escena`.

### Task 3: Motor con regiones sucias, reloj y capa de prueba

**Files:**
- Create: `crates/lumen-core/src/capa/mod.rs`, `capa/parpadeo.rs`, `motor.rs`, `tests/incremental.rs`

**Interfaces:**
- Consumes: `Rect`, `fusionar`, `Escena`, `CapaDef`, `Fondo`.
- Produces:
  ```rust
  pub struct Contexto { pub ancho: u32, pub alto: u32, pub escala_px: f32, pub semilla: u64 }
  pub trait Capa {
      /// Contribución estática (se pinta una vez en la base). Por defecto nada.
      fn pintar_base(&self, _base: &mut tiny_skia::Pixmap) {}
      /// Instante (s) del próximo cambio visible a partir de t; None = nunca.
      fn proximo_cambio(&self, t: f64) -> Option<f64>;
      /// Avanza el estado a t y añade los rects que cambian (posición vieja y nueva).
      fn actualizar(&mut self, t: f64, sucio: &mut Vec<Rect>);
      /// Pinta los elementos que tocan `recorte` en `lienzo`, un pixmap del tamaño de `recorte`
      /// cuyo píxel (0,0) es el (recorte.x, recorte.y) de pantalla (dibujar con translate(-x,-y)).
      fn pintar(&self, lienzo: &mut tiny_skia::Pixmap, recorte: &Rect);
      /// fps que pide la capa (se limita a fps_max).
      fn fps(&self) -> u32;
  }
  pub fn construir_capa(def: &CapaDef, ctx: &Contexto, dir: &Path) -> Result<Box<dyn Capa>, String>;
  pub struct Motor { /* base, marco: Pixmap, capas, fps_max, ultimo_t */ }
  impl Motor {
      pub fn new(esc: &Escena, dir: &Path, ancho: u32, alto: u32, fps_max: u32, semilla: u64) -> Motor; // capas con error se omiten y se anotan en avisos()
      pub fn avisos(&self) -> &[String];
      pub fn proximo_tick(&self, t: f64) -> Option<f64>;
      pub fn tick(&mut self, t: f64) -> Vec<Rect>;        // ya fusionados (max MAX_RECTS_TICK = 256), recortados a pantalla
      pub fn marco(&self) -> &tiny_skia::Pixmap;
      pub fn redimensionar(&mut self, ancho: u32, alto: u32); // el siguiente tick devuelve [rect_total()]
      pub fn rect_total(&self) -> Rect;
      pub fn forzar_completo(&mut self);
      pub fn render_completo(esc: &Escena, dir: &Path, ancho: u32, alto: u32, semilla: u64, t: f64) -> tiny_skia::Pixmap; // referencia para tests
  }
  ```
  - Capa `parpadeo` (params: `x`,`y` fracciones, `lado` px, `periodo` s, `color`): un cuadrado visible en la primera mitad de cada periodo. Es la carga mínima para la medición de Task 6.
- Reloj: `proximo_tick(t)` = mínimo de `proximo_cambio` de las capas, pero nunca antes de `ultimo_t + 1/min(fps_capa, fps_max)` para esa capa. `tick(t)` con `t` muy posterior hace una sola actualización (sin bucles de recuperación).
- Render de un tick: por cada rect sucio, copiar la base al marco en ese rect y pintar todas las capas recortadas a él, en orden.

- [ ] **Step 1: Tests** (`tests/incremental.rs`, con una escena `parpadeo` de dos cuadrados de periodos distintos):
  - `incremental_igual_a_completo`: tras ticks en t = 0, 0.1 … 5.0, `marco()` es idéntico píxel a píxel a `render_completo(…, t)`. Helper genérico `verificar_incremental(escena_toml, ancho, alto, ts)`, reutilizado en Tasks 4, 5 y 7.
  - `escena_quieta_duerme`: solo fondo → `proximo_tick(0.0) == None` y `tick` devuelve vacío.
  - `respeta_fps_max`: `parpadeo` con `periodo = 0.01` y `fps_max = 10` → `proximo_tick(t) - t ≥ 0.1 - 1e-9`.
  - `salto_de_tiempo_un_solo_tick`: `tick(0.0)` y luego `tick(36000.0)` → resultado igual a `render_completo(t=36000)`, y la llamada tarda < 50 ms.
  - `redimensionar_igual_a_nuevo`: motor 1920×1080, `redimensionar(1280,720)`, `tick(t)` → igual a `Motor::new(1280,720)` + `tick(t)`.
  - `capa_desconocida_se_omite`: `tipo = "lluvia"` → motor funciona y `avisos()` la menciona.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(core): motor con regiones sucias y reloj`.

### Task 4: Binario con ventana, socket de control y modo render

**Files:**
- Create: `crates/lumen/Cargo.toml`, `src/main.rs`, `src/ventana.rs`, `src/control.rs`, `src/render_cli.rs`

**Interfaces:**
- Consumes: `Motor`, `Escena`, `Config`.
- Produces:
  - `lumen` (sin args): lee `~/.config/lumen/config.toml`. Hasta Task 8 muestra la primera escena de `carpeta` por orden alfabético. Abre una ventana `winit` de título `lumen-renderer`, sin decoraciones y del tamaño del monitor principal. Escala física = tamaño del monitor × `escala`.
  - `lumen render <escena.toml> [--segundos N=10] [--ancho 1920 --alto 1080] [--salida DIR=./render] [--semilla S=1]`: simula ticks con el reloj del motor (sin dormir), escribe `DIR/NNNN.png` cada vez que hay regiones sucias (máximo 300 PNG) y `DIR/resumen.json` con `{ "ticks", "presentados", "pixeles_sucios_medio", "ms_render_medio" }`.
  - Socket `$XDG_RUNTIME_DIR/lumen.sock` (se borra al salir y si quedó uno viejo al arrancar): órdenes de una línea `pausa`, `sigue`, `siguiente`, `recarga`; responde `ok` u `orden desconocida`. Llega al bucle como `EventLoopProxy::send_event`.
  - `pub enum Orden { Pausa, Sigue, Siguiente, Recarga }` en `control.rs`.
- Presentación: convertir solo los rects sucios del `Pixmap` RGBA premultiplicado a `0RGB` u32 en el buffer de softbuffer, y `present_with_damage(&rects)`. Sin rects, no se pide buffer ni se presenta. El bucle usa `ControlFlow::WaitUntil(instante de proximo_tick)`, o `Wait` si es `None` o está en pausa.
- Las órdenes `siguiente` y `recarga` se aceptan pero no hacen nada hasta Task 8.

- [ ] **Step 1: Tests:** `control::tests::parsea_ordenes` (las 4 órdenes, espacios y mayúsculas toleradas, basura → `None`); `render_cli` test de integración (`tests/render.rs`) con una escena `parpadeo` de 2 s → crea PNGs y un `resumen.json` con `presentados > 0`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5: Prueba manual:** crear `~/.config/lumen/config.toml` con `carpeta` apuntando a un directorio con `prueba.toml` (`parpadeo`). Correr `cargo run --release -p lumen`: se ve una ventana negra con un cuadrado que parpadea. `echo pausa | nc -U $XDG_RUNTIME_DIR/lumen.sock` → se detiene; `sigue` → continúa. Con `top`, CPU < 1%.
- [ ] **Step 6:** Commit `feat(lumen): ventana softbuffer, socket de control y modo render`.

### Task 5: Extensión GNOME mínima (lanzar, ocultar, clonar al fondo, pausar)

**Files:**
- Create: `gnome-extension/lumen@darkware/metadata.json` (`shell-version: ["51"]`, uuid `lumen@darkware`, nombre "Lumen"), `extension.js`, `toml.js`

**Interfaces:**
- Consumes: binario `lumen`, ventana `lumen-renderer`, socket `lumen.sock`.
- Produces: `toml.js` con `leer(path) -> Object` y `escribir(path, obj)` para el subconjunto plano `clave = valor` (string, entero, float, bool), conservando sin tocar todo lo que haya desde `[monitores]` en adelante (usado por prefs en Task 9).
- Referencia de mecanismo: `~/.local/share/gnome-shell/extensions/hanabi-extension@jeffshee.github.io/extension.js` (clase `LiveWallpaper`: `Clutter.Clone` dentro del `backgroundActor` de cada `BackgroundManager`; overrides que ocultan la ventana del renderer de `get_window_actors`, Alt-Tab, overview y barra de tareas; ventana mantenida minimizada). Replicar solo eso, identificando por título `lumen-renderer`. Sin `Shell.GLSLEffect`.
- Comportamiento:
  - `enable()`: si Hanabi está activo, `console.warn('Lumen: Hanabi está activo; desactívalo para usar Lumen')` y no hacer nada más. Si no, lanzar el binario (`binario` de config, por defecto `~/.local/bin/lumen`) con `Gio.Subprocess`. Relanzar si muere con espera 1, 2, 4, 8… hasta 60 s; tras 5 fallos seguidos en menos de 60 s cada uno, dejar de intentar y registrarlo.
  - Pausa: con `pausar_con_foco`, pausa si hay una ventana normal con foco. Con `pausar_maximizada`, pausa si hay una ventana maximizada o a pantalla completa en el monitor principal. Se envía `pausa`/`sigue` por socket (`Gio.SocketClient` + `Gio.UnixSocketAddress`) solo cuando el estado cambia.
  - `escala` < 1: el motor entrega una ventana más pequeña y el clon se estira al tamaño del monitor (`set_scale` o tamaño del actor). El motor nunca escala.
  - `disable()`: quitar el clon y los overrides, enviar SIGTERM al proceso y esperar a que termine. El fondo normal vuelve.

- [ ] **Step 1: Test** de `toml.js` ejecutable con `gjs -m gnome-extension/lumen@darkware/toml.test.js`: ida y vuelta de los 8 campos de Config. Una línea `[monitores]` con contenido debe conservarse literal.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5: Prueba manual** (en Wayland, una extensión nueva solo se carga en una sesión nueva):
  1. Copiar la extensión a `~/.local/share/gnome-shell/extensions/` y el binario release a `~/.local/bin/lumen`.
  2. Desactivar Hanabi y pedir al usuario que cierre e inicie sesión.
  3. Activar con `gnome-extensions enable lumen@darkware`.
  4. Comprobar:
     - el cuadrado de la escena `parpadeo` parpadea en el fondo;
     - la ventana `lumen-renderer` no aparece en Alt-Tab, el overview ni el dock;
     - al enfocar una ventana el motor se pausa (lo dice el log del motor);
     - `pkill lumen` → se relanza solo.
- [ ] **Step 6:** Commit `feat(gnome): extensión mínima lumen@darkware`.

### Task 6: Medición y puerta de riesgo (spec §9.1)

**Files:**
- Create: `tools/medir-gpu.sh`

**Interfaces:**
- Produces: `tools/medir-gpu.sh <segundos> [pid]`. Imprime el % de GPU Intel ocupada (delta de `/sys/class/drm/card1/gt/gt0/rc6_residency_ms`) y, si se da `pid`, el % de CPU (delta de `/proc/pid/stat` utime+stime) y el RSS en MB. Una línea por medida, formato `gpu=NN% cpu=N.N% rss=NNMB`.

- [ ] **Step 1:** Escribir el script y probarlo sin fondo animado (Lumen desactivado), con el escritorio vacío, 60 s. Anotar la referencia (se espera ~14%).
- [ ] **Step 2:** Con Lumen y la escena `parpadeo` (un cuadrado de 8 px que cambia a 10 fps), escritorio vacío, 60 s.
- [ ] **Step 3: Puerta.** Si GPU ≤ referencia + 4 puntos, el clon respeta las regiones sucias: seguir con Task 7. Si no, **parar y avisar al coordinador**: la presentación en Linux tiene que pasar a la alternativa de spec §9.1 (memoria compartida + actor propio). Eso necesita replanificar Tasks 4–5 antes de seguir.
- [ ] **Step 4:** Anotar los resultados en `docs/mediciones.md` y hacer commit `chore: script de medición y resultado de la puerta de riesgo`.

### Task 7: Capas `estrellas`, `onda`, `polvo`, `svg`

**Files:**
- Create: `crates/lumen-core/src/capa/{estrellas,onda,polvo,svg}.rs`; registrar en `construir_capa`.

**Interfaces:**
- Consumes: trait `Capa`, `Contexto`, `verificar_incremental` (Task 3).
- Produces: los cuatro tipos con los parámetros y valores por defecto del ejemplo de spec §7.3. Comportamiento que fija este plan:
  - `estrellas`: posiciones fijas por `semilla` (0 → aleatoria). Solo las estrellas que titilan cambian; su brillo es una función suave del tiempo (seno con fase propia), cuantizada a 8 bits. Una estrella solo genera rect sucio si su valor cuantizado cambia. `reordenar_cada` > 0: a esa hora se genera un nuevo conjunto y se funde en 2 s (las viejas bajan, las nuevas suben). Estrella = círculo con borde suave (antialias de tiny-skia), sin blur.
  - `onda`: cada línea es la suma de 2–3 senos con longitudes del rango `longitud`, desfasados por línea. Se pinta como trazo de `grosor` más un halo: el mismo trazo con grosor ×4 y opacidad `brillo_halo`. Rect sucio = banda horizontal completa `y ± (amplitud + halo)`.
  - `polvo`: partículas que derivan en `direccion` a velocidades del rango `deriva` y reaparecen por el borde opuesto. Rect sucio = posición vieja ∪ nueva de cada partícula que se movió al menos un píxel.
  - `svg`: rasteriza `archivo` (relativo a la carpeta de la escena) con `resvg` en `pintar_base`, en `x`,`y`,`ancho` (fracciones; alto según la proporción). `proximo_cambio` → `None`. Si falta el archivo, error de construcción (la capa se omite con aviso).

- [ ] **Step 1: Tests**, uno por capa: `verificar_incremental` con cada capa sola y una escena con las cuatro juntas, a 640×360, t = 0…20 s en pasos de su fps. Además:
  - `estrellas_pocas_regiones`: 400 estrellas con `titilan = 0.15` → `pixeles_sucios` medio por tick < 2% de la pantalla.
  - `estrellas_reordenar`: con `reordenar_cada = 5`, en t ∈ [5, 7] hay cambios en estrellas que no titilan; antes de 5, no.
  - `onda_banda`: los rects sucios caen dentro de la banda esperada.
  - `svg_estatica`: `proximo_tick == None` con solo una capa `svg`; con el archivo ausente, aviso.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(core): capas estrellas, onda, polvo y svg`.

### Task 8: Rotador de escenas y vigilancia de carpeta/config

**Files:**
- Create: `crates/lumen-core/src/rotador.rs`, `crates/lumen/src/vigilante.rs`; modificar `ventana.rs` para usar `Rotador` en vez de `Motor` directo y conectar `siguiente`/`recarga`.

**Interfaces:**
- Consumes: `Motor`, `Escena`, `Config`.
- Produces:
  ```rust
  pub struct Rotador { /* lista, índice, motor actual, motor saliente + inicio fundido */ }
  impl Rotador {
      pub fn new(carpeta: &Path, cfg: &Config, ancho: u32, alto: u32, t: f64) -> Rotador;
      pub fn proximo_tick(&self, t: f64) -> Option<f64>;   // incluye la hora de rotación
      pub fn tick(&mut self, t: f64) -> Vec<Rect>;          // durante el fundido: pantalla completa
      pub fn marco(&self) -> &tiny_skia::Pixmap;
      pub fn siguiente(&mut self, t: f64);
      pub fn recargar_lista(&mut self, t: f64);             // carpeta cambió
      pub fn recargar_actual(&mut self, t: f64);            // archivo actual cambió
      pub fn aplicar_config(&mut self, cfg: &Config, t: f64);
      pub fn redimensionar(&mut self, ancho: u32, alto: u32);
      pub fn escena_actual(&self) -> Option<&str>;
      pub fn avisos(&mut self) -> Vec<String>;              // drena avisos pendientes
  }
  ```
  - Multimonitor preparado (spec §7.8): un `Rotador` es una "salida"; `ventana.rs` guarda un `Vec` de salidas con su ventana, pero en esta fase crea solo la del monitor principal.
  - Lista = `*.toml` de la carpeta (sin recursión), alfabética o barajada según `orden`. Las inválidas se saltan con aviso. Lista vacía → marco negro y `proximo_tick == None`.
  - Fundido de 1,5 s: mezcla alfa del marco saliente y el entrante, a `fps_max`.
  - `vigilante.rs`: `notify` sobre la carpeta y `config.toml`, con espera de 300 ms para agrupar eventos. Envía al bucle `Recarga` (lista o actual) o `Config`.

- [ ] **Step 1: Tests** (directorios temporales con `tempfile`):
  - `carpeta_vacia_negro`: marco todo negro, `proximo_tick == None`, aviso presente.
  - `carpeta_inexistente_negro`: igual, sin pánico.
  - `aparece_escena_valida`: carpeta vacía, se escribe un toml, `recargar_lista` → `escena_actual() == Some("…")`.
  - `rota_a_su_hora`: `rotar_cada = 1`; con 2 escenas, en t = 60 s comienza el fundido y en t = 61,5 s la actual es la segunda.
  - `rotar_cero_no_rota`.
  - `recarga_invalida_conserva_anterior`: el archivo actual pasa a TOML roto → sigue la misma escena, con aviso.
  - `fundido_completo_al_final`: en t = inicio + 1,5 s el marco es igual a `render_completo` de la escena nueva.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implementar. **Step 4:** Run → PASS.
- [ ] **Step 5: Prueba manual:** con el motor en marcha, añadir una escena a la carpeta (aparece en la rotación), editar la actual (cambia al guardar), `echo siguiente | nc -U …` (fundido a la siguiente).
- [ ] **Step 6:** Commit `feat: rotador de escenas y recarga en caliente`.

### Task 9: Escenas de ejemplo y pantalla de opciones

**Files:**
- Create: `escenas/{estrellas,onda,polvo}.toml`, `gnome-extension/lumen@darkware/prefs.js`

**Interfaces:**
- Consumes: capas (Task 7), `toml.js` (Task 5), modo `lumen render` (Task 4).
- Produces:
  - Tres escenas que imiten los vídeos de `~/Videos/Wallpapers/amoled-*.mp4`, con fondo `#000000`:
    - `estrellas`: campo de puntos blancos tenues que titilan;
    - `onda`: dos líneas, cian `#22d3ee` y violeta `#a855f7`, en el 83% inferior, ondulando muy lento;
    - `polvo`: puntos que derivan despacio.
  - Comparar con fotogramas de referencia (`ffmpeg -ss 2 -i … -frames:v 1 ref.png`) y PNG de `lumen render`.
  - `prefs.js` (Adw.PreferencesPage), que lee y escribe `~/.config/lumen/config.toml` con `toml.js`:
    - carpeta: `Gtk.FileDialog.select_folder`;
    - fps máximo: SpinRow 1–60;
    - rotar cada (min, 0 = nunca): SpinRow 0–1440;
    - orden: ComboRow Alfabético/Aleatorio;
    - pausar con foco y pausar con ventana maximizada: SwitchRow;
    - escala: SpinRow 0.25–1.0, paso 0.05;
    - botón "Siguiente escena", que envía `siguiente` por socket.

- [ ] **Step 1:** Para cada escena, `lumen render escenas/X.toml --segundos 20 --salida /tmp/…/X` y comparar a ojo con el fotograma de referencia del vídeo. Ajustar parámetros hasta que el aspecto se parezca. `resumen.json` de `estrellas`: `pixeles_sucios_medio` < 2% de 1920×1080.
- [ ] **Step 2:** Implementar `prefs.js`; abrir `gnome-extensions prefs lumen@darkware`. Cambiar cada opción y comprobar que `config.toml` cambia y que el motor reacciona (el vigilante de Task 8) sin reiniciar.
- [ ] **Step 3:** Commit `feat: escenas de ejemplo y opciones`.

### Task 10: Instalación, convivencia con Hanabi y medición final

**Files:**
- Create: `install.sh`, `README.md` (instalar, opciones, formato de escena resumido, cómo medir)
- Modify: `~/.local/bin/live-wallpaper-auto` (fuera del repo; guardar copia `.bak-lumen` antes de tocarlo)

**Interfaces:**
- Consumes: todo lo anterior.
- Produces: `install.sh` idempotente:
  1. `cargo build --release`;
  2. copiar el binario a `~/.local/bin/lumen`, la extensión a su carpeta y las escenas a `~/.local/share/lumen/escenas/` (sin sobrescribir escenas que el usuario haya editado: copiar solo si no existen);
  3. crear `~/.config/lumen/config.toml` con los valores por defecto si no existe;
  4. `gnome-extensions disable hanabi-extension@jeffshee.github.io`;
  5. avisar de que hay que iniciar sesión de nuevo para activar `lumen@darkware`.
- `live-wallpaper-auto`: **solo si el usuario lo confirma** (durante las pruebas pidió que Lumen corra siempre): `UUID=lumen@darkware` en vez de Hanabi. Se mantiene el resto (ahorro de energía, juegos, parche de Hide Top Bar).

- [ ] **Step 1:** Ejecutar `./install.sh` dos veces: la segunda no cambia nada ni pisa escenas o config.
- [ ] **Step 2:** Cambiar `live-wallpaper-auto` y reiniciar su servicio (`systemctl --user restart live-wallpaper-auto`). Comprobar que en power-saver la extensión Lumen se desactiva y vuelve después.
- [ ] **Step 3: Medición final** con `tools/medir-gpu.sh 60 $(pgrep -x lumen)`, escritorio vacío, para `estrellas`, `onda` y `polvo` (orden `siguiente` entre medidas). Criterios de Global Constraints: GPU ≤ 20% / 25% / 25%, CPU < 2%, RSS < 40 MB. Anotar en `docs/mediciones.md` junto a la referencia de Hanabi (~50%).
- [ ] **Step 4: Verificación de Review Focus 5:** `pkill -9 lumen` cinco veces seguidas → se relanza con espera creciente, y tras el quinto fallo se ve el fondo normal de GNOME y el log lo dice.
- [ ] **Step 5:** Commit `feat: instalación y medición final`.
