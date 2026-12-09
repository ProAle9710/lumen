// Ejecutar: gjs -m gnome-extension/lumen@darkware/toml.test.js
import GLib from 'gi://GLib';
import System from 'system';
import {leer, escribir, flotante} from './toml.js';

let fallos = 0;
function igual(a, b, msg) {
    const ord = o => (o && typeof o === 'object') ? Object.fromEntries(Object.entries(o).sort()) : o;
    const sa = JSON.stringify(ord(a)), sb = JSON.stringify(ord(b));
    if (sa !== sb) { fallos++; printerr(`FALLO ${msg}: ${sa} != ${sb}`); }
}

const dir = GLib.dir_make_tmp('lumen-toml-XXXXXX');
const ruta = `${dir}/sub/config.toml`;
const cola = '[monitores]\n# comentario\n"DP-1" = { escena = "a \\"b\\"" }\nx = 1\n';

const cfg = {
    carpeta: '~/escenas con "comillas" \\ y\ttab',
    fps_max: 15,
    rotar_cada: 0,
    orden: 'aleatorio',
    pausar_con_foco: false,
    pausar_maximizada: true,
    escala: flotante(1),
    binario: '~/.local/bin/lumen',
};

// 1. Archivo nuevo, sin tabla.
escribir(ruta, cfg);
let r = leer(ruta);
igual(r, {...cfg, escala: 1}, 'ida y vuelta (archivo nuevo)');
igual(GLib.file_get_contents(ruta)[1].length > 0 && new TextDecoder().decode(GLib.file_get_contents(ruta)[1]).includes('escala = 1.0'), true, 'escala float escrita como 1.0');

// 2. Archivo con comentarios, clave desconocida y [monitores].
const original = `# Mi config\nfps_max = 10  # fps\nclave_rara = "x"\nescala = 0.5\n\n${cola}`;
GLib.file_set_contents(ruta, original);
escribir(ruta, {...cfg, escala: 0.75});
const txt = new TextDecoder().decode(GLib.file_get_contents(ruta)[1]);
igual(txt.endsWith(cola), true, '[monitores] literal');
igual(txt.includes('# Mi config'), true, 'comentario inicial');
igual(txt.includes('fps_max = 15  # fps'), true, 'comentario final conservado');
igual(txt.includes('clave_rara = "x"'), true, 'clave desconocida');
r = leer(ruta);
igual(r, {...cfg, escala: 0.75, clave_rara: 'x'}, 'ida y vuelta (archivo existente)');

// 3. Segunda escritura idéntica no cambia nada.
escribir(ruta, {...cfg, escala: 0.75});
igual(new TextDecoder().decode(GLib.file_get_contents(ruta)[1]), txt, 'idempotente');

// 4. Inexistente -> {}.
igual(leer(`${dir}/no-existe.toml`), {}, 'archivo inexistente');

if (fallos) { printerr(`${fallos} fallo(s)`); System.exit(1); }
print('toml.test.js: OK');
