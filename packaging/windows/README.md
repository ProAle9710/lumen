# Empaquetado MSI (Windows)

Requisitos: .NET SDK, Rust (msvc) y WiX v5.

```powershell
dotnet tool install --global wix --version 5.0.2
wix extension add -g WixToolset.Util.wixext/5.0.2
cargo build --release -p lumen --locked
cargo test --workspace --locked --release
wix build packaging\windows\lumen.wxs -arch x64 -ext WixToolset.Util.wixext -d Version=0.1.0 -d BinDir="$PWD\target\release" -o Lumen-0.1.0-x64.msi
```

El MSI instala en `Program Files\Lumen` (lumen.exe + `escenas\`), crea el acceso directo del menú Inicio y registra el inicio automático (HKLM Run). `lumen.ico` se generó con ImageMagick a partir de `gnome-extension/iconos`.

`BinDir` debe ser una ruta absoluta. Al terminar la instalación interactiva, Lumen se lanza sin elevar (WixShellExec de Util, en `InstallUISequence`); en instalación silenciosa no se lanza y arranca al iniciar sesión.

## Release (CI)

`.github/workflows/release.yml`: job `build` (permisos de solo lectura, sube el MSI como artefacto) y job `release` (solo en tags `v*`, `contents: write`, crea el release con `gh`). Los tags con `-` o `v0.*` se publican como prerelease con un aviso de que no está firmado (SmartScreen). Las builds de `workflow_dispatch` usan la versión `0.0.<run_number % 65535>`. Las acciones de terceros (`dtolnay/rust-toolchain`, `Swatinem/rust-cache`) están fijadas por SHA.
