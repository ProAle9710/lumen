# Lumen — fase Windows (MSI + releases privados)

Diseño: `docs/superpowers/specs/2026-12-09-lumen-design.md` §7.7. No se puede probar Windows en esta
máquina: se verifica con `cargo check/clippy --target x86_64-pc-windows-gnu` aquí y con la build real
(msvc) en GitHub Actions. La primera versión sale como *prerelease* hasta que alguien la pruebe en Windows.

## Decisiones (Claude, 2026-12-09)
- Plataforma en el binario tras `cfg(unix)` / `cfg(windows)`; `lumen-core` sigue sin nada de plataforma.
- Windows: sin socket de control (no hay extensión). Instancia única con mutex con nombre.
- Rutas Windows: config `%APPDATA%\Lumen\config.toml`; escenas por defecto `<carpeta del exe>\escenas`
  (el MSI las instala ahí); `~` se expande con `USERPROFILE`.
- Detrás de los iconos: WorkerW (`0x052C` a `Progman`), con variante Windows 11 24H2+ (WorkerW hijo de Progman).
- Pausa en el propio motor (sondeo cada 1 s, barato): pausa manual, ahorro de batería (`pausar_ahorro`),
  pantalla completa (`SHQueryUserNotificationState` / ventana que cubre el monitor), maximizada
  (`pausar_maximizada`), foco (`pausar_con_foco`).
- Bandeja (`tray-icon`): Siguiente escena, Pausar/Seguir, Elegir carpeta… (`rfd`), Fps, Rotar cada,
  Abrir carpeta de escenas, Salir. Cambios se escriben en `config.toml` y se recargan como en Linux.
- MSI con WiX (v5, `dotnet tool`) en `packaging/windows/`: per-machine en `Program Files\Lumen`, escenas,
  acceso en el menú Inicio, inicio automático (`HKLM\...\Run`), `MajorUpgrade`, desinstala limpio.
- Releases: workflow `.github/workflows/release.yml` en `windows-latest` al empujar un tag `v*`
  (y `workflow_dispatch` para builds de prueba como artefacto). El repo es privado, así que los releases
  solo los ve quien tenga acceso al repo.

## Tareas
1. Port del motor: Cargo por plataforma, rutas, señales/socket solo Unix, instancia única, WorkerW.
2. Pausa automática y bandeja en Windows.
3. Empaquetado MSI + workflow de release (en paralelo con 1).
4. Auditoría del bloque, tag `v0.1.0` como prerelease y comprobación del release.
