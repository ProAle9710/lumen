# Lumen

> **Sobre todo eficiente.**

Fondo de escritorio animado, nativo y escrito en Rust, para GNOME (Wayland) y Windows. Las escenas son arte ASCII que se dibuja a pocos fotogramas por segundo y solo redibuja las celdas que cambian, así que el consumo de CPU y batería es muy bajo.

Funciona con varios monitores (GNOME y Windows): cada uno muestra el fondo animado con la misma escena sincronizada, y la pausa (ventana a pantalla completa, etc.) se aplica por monitor.

## Capturas

| | |
|---|---|
| ![Toro](docs/capturas/toro.png) | ![Sólidos](docs/capturas/solidos.png) |
| ![Planeta](docs/capturas/planeta.png) | ![Océano](docs/capturas/oceano.png) |
| ![Acuario](docs/capturas/acuario.png) | ![Fuego](docs/capturas/fuego.png) |
| ![Velero](docs/capturas/velero.png) | ![Plasma](docs/capturas/plasma.png) |
| ![Nudo](docs/capturas/nudo.png) | ![Saturno](docs/capturas/saturno.png) |
| ![Medusas](docs/capturas/medusas.png) | ![Faro](docs/capturas/faro.png) |
| ![Aurora](docs/capturas/aurora.png) | ![Ciudad](docs/capturas/ciudad.png) |
| ![Tormenta](docs/capturas/tormenta.png) | |

## Instalación

### Fedora (GNOME)

1. Descarga el RPM más reciente desde [Releases](https://github.com/ProAle9710/lumen/releases).
2. Instálalo y habilita la extensión:

```sh
sudo dnf install ./lumen-*.rpm
gnome-extensions enable lumen@darkware
```

3. Cierra sesión y vuelve a entrar.

El RPM instala la extensión completa (`extension.js`, `monitores.js` y el resto de archivos); si la copias a mano, incluye también `monitores.js`.

### Windows

Descarga el MSI desde [Releases](https://github.com/ProAle9710/lumen/releases) y ejecútalo. El instalador no está firmado, así que SmartScreen mostrará un aviso: pulsa «Más información» y «Ejecutar de todas formas».

Al hacer clic derecho en el escritorio aparece «Siguiente fondo (Lumen)», que pasa a la siguiente escena (en Windows 11, dentro de «Mostrar más opciones»). También se puede lanzar a mano con `lumen.exe siguiente`.

## Configuración

Lumen lee `~/.config/lumen/config.toml`. Todas las claves son opcionales:

| Clave | Por defecto | Descripción |
|---|---|---|
| `carpeta` | `/usr/share/lumen/escenas` (o `~/.local/share/lumen/escenas` si existe) | Carpeta con las escenas `.toml`. |
| `binario` | `/usr/bin/lumen` | Ruta del motor. |
| `fps_max` | `10` | Tope de fotogramas por segundo (1–60). |
| `rotar_cada` | `10` | Minutos entre escenas; `0` desactiva la rotación (0–1440). |
| `orden` | `"alfabetico"` | `"alfabetico"` o `"aleatorio"`. |
| `primera` | `"ascii-faro"` | Escena (nombre sin extensión) que va siempre la primera: la que se muestra al arrancar y la primera de la rotación, también con `orden = "aleatorio"`. Vacío (`""`) la desactiva; si no existe en la carpeta se ignora. |
| `escala` | `1.0` | Resolución de dibujo (0.25–1.0). |
| `pausar_con_foco` | `false` | Pausa mientras hay una ventana con foco. |
| `pausar_maximizada` | `true` | Pausa si una ventana maximizada tapa el fondo. |
| `solo_visible` | `false` | Experimental, solo GNOME: pinta solo la parte del fondo que no tapan las ventanas. Con ventanas translúcidas (p. ej. terminales con transparencia) se ve el fondo congelado detrás. |
| `pausar_ahorro` | `true` | Pausa con el ahorro de batería activo. |

En Windows las escenas se buscan en la carpeta `escenas` junto al ejecutable.

## Crear una escena

Una escena es un archivo `.toml` en la carpeta de escenas. Ejemplo mínimo:

```toml
nombre = "Mi toro"
fondo = "#000000"

[[capa]]
tipo = "ascii"
modo = "toro"
escala = 1                  # celda = 8 * escala px (1 = más detalle)
color = "#ffffff"
brillo = [0.1, 0.65]
fps = 15
velocidad = 0.35
```

Cada modo acepta sus propios parámetros; los de cada uno están en las escenas de ejemplo de `escenas/`.

Escenas incluidas (17):

- `toro`: donut 3D giratorio.
- `solidos`: sólidos platónicos girando.
- `nudo`: nudo de trébol 3D.
- `planeta`: la Tierra real girando, con nubes, hielo polar y luz (`superficie = "ruido"` para un planeta inventado).
- `saturno`: planeta con anillos y lunas.
- `lava`: lámpara de lava.
- `medusas`: medusas que laten y suben.
- `newton`: cuna de Newton.
- `oceano`: mar nocturno en líneas.
- `faro`: faro con su haz sobre el mar; al apuntar al espectador deslumbra de forma gradual (`deslumbrar`, 0 lo desactiva).
- `aurora`: aurora boreal sobre montañas.
- `velero`: velero nocturno con luna, estrellas y estrellas fugaces.
- `ciudad`: ciudad junto al río con un puente por el que cruza un tren.
- `tormenta`: nubes con relámpagos, rayos y lluvia sobre el mar.
- `fuego`: fogata.
- `acuario`: peces, burbujas y algas.
- `plasma`: plasma clásico de senos.

Siguen disponibles, sin escena de ejemplo, los modos `campo`, `lluvia`, `vida`, `cerebro`, `hormiga`, `elemental`, `ciclico`, `reaccion` e `interferencia` (autómatas y ruido).

Para una vista previa sin tocar el fondo:

```sh
lumen render mi-escena.toml --segundos 10 --ancho 1280 --alto 720 --salida /tmp/vista
```

Genera una secuencia de PNG en la carpeta indicada.

## Compilar desde el código

```sh
cargo build --release -p lumen          # binario en target/release/lumen
packaging/fedora/build-rpm.sh 1.0.0     # RPM en target/rpm/
```

## Licencia

[MIT](LICENSE)

Costas de la escena `planeta`: [Natural Earth](https://www.naturalearthdata.com/) (dominio público), convertidas con `tools/tierra_mascara.py`.
