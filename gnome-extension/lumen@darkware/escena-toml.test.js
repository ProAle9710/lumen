// Prueba de escena-toml.js. Ejecutar con: gjs -m escena-toml.test.js
import System from 'system';
import {analizar, fijar} from './escena-toml.js';

let fallos = 0;
function igual(a, b, msg) {
    const sa = JSON.stringify(a), sb = JSON.stringify(b);
    if (sa !== sb) { fallos++; printerr(`FALLO ${msg}\n  obtenido: ${sa}\n  esperado: ${sb}`); }
}

const ESTRELLAS = `nombre = "Estrellas"
fondo = "#000000"

[[capa]]
tipo = "estrellas"
cantidad = 260
tamano = [0.6, 1.8]
color = "#ffffff"
brillo = [0.05, 1.0]           # de casi apagada a plena luz
titilan = 0.45                 # casi la mitad titila
periodo_titileo = [1.5, 4.0]  # más rápido
fps = 8
reordenar_cada = 300
`;
const ONDA = `nombre = "Onda"
fondo = "#000000"

[[capa]]
tipo = "onda"
lineas = [ { color = "#22d3ee", grosor = 1.8 }, { color = "#a855f7", grosor = 1.5 } ]
y = 0.83
amplitud = 0.045
longitud = [0.8, 1.8]
velocidad = 0.02
brillo_halo = 0.5
fps = 24                        # 24 divide 144 Hz: movimiento parejo
`;
const POLVO = `nombre = "Polvo"
fondo = "#000000"

[[capa]]
tipo = "polvo"
cantidad = 90
tamano = [0.6, 1.6]
color = "#ffffff"
brillo = [0.3, 0.9]
deriva = [0.002, 0.008]
direccion = 200
fps = 6
`;

// Análisis
let a = analizar(ESTRELLAS);
igual(a.cabecera, {nombre: 'Estrellas', fondo: '#000000'}, 'cabecera estrellas');
igual(a.capas.length, 1, 'una capa');
igual(a.capas[0].tipo, 'estrellas', 'tipo');
igual(a.capas[0].valores.brillo, [0.05, 1], 'array con comentario');
igual(a.capas[0].valores.fps, 8, 'entero');
a = analizar(ONDA);
igual(a.capas[0].valores.lineas, [{color: '#22d3ee', grosor: 1.8}, {color: '#a855f7', grosor: 1.5}], 'lineas onda');
a = analizar(POLVO);
igual(a.capas[0].valores.deriva, [0.002, 0.008], 'deriva');
igual(analizar('x = ?\n[[capa]]\ntipo = "a"\nraro = {{\nb = true\n').capas[0].valores, {b: true}, 'lo no reconocido se ignora');

// Ida y vuelta: reescribir un valor con sí mismo no cambia el texto
for (const [nom, t] of [['estrellas', ESTRELLAS], ['onda', ONDA], ['polvo', POLVO]]) {
    let x = t;
    const p = analizar(t);
    x = fijar(x, null, 'fondo', p.cabecera.fondo);
    for (const [k, v] of Object.entries(p.capas[0].valores)) x = fijar(x, 0, k, v);
    // los floats con ceros finales (1.0, 4.0) se normalizan a enteros; comparar por análisis
    igual(analizar(x), p, `ida y vuelta ${nom}`);
}
igual(fijar(ONDA, 0, 'lineas', analizar(ONDA).capas[0].valores.lineas), ONDA, 'lineas idempotente');

// Comentario final conservado y alineación
let r = fijar(ESTRELLAS, 0, 'titilan', 0.3);
igual(r.includes('titilan = 0.3                  # casi la mitad titila'), true, 'comentario y alineación');
r = fijar(ONDA, 0, 'fps', 12);
igual(r.includes('fps = 12                        # 24 divide 144 Hz: movimiento parejo'), true, 'comentario fps');
igual(fijar(ESTRELLAS, 0, 'brillo', [0.1, 0.9]).includes('brillo = [0.1, 0.9]            # de casi'), true, 'array con comentario');

// Formato
igual(fijar(POLVO, 0, 'direccion', 180.5).includes('direccion = 180.5\n'), true, 'float');
igual(fijar(POLVO, 0, 'direccion', 180).includes('direccion = 180\n'), true, 'entero');
igual(fijar(POLVO, 0, 'deriva', [0.0015, 0.01]).includes('deriva = [0.0015, 0.01]\n'), true, 'cuatro decimales');
igual(fijar(POLVO, null, 'nombre', 'a "b"').startsWith('nombre = "a \\"b\\""\n'), true, 'string escapada');

// Insertar clave inexistente
r = fijar(ESTRELLAS, 0, 'extra', true);
igual(r.endsWith('reordenar_cada = 300\nextra = true\n'), true, 'insertar en capa');
r = fijar(ESTRELLAS, null, 'autor', 'yo');
igual(r.startsWith('nombre = "Estrellas"\nfondo = "#000000"\nautor = "yo"\n\n[[capa]]'), true, 'insertar en cabecera');

// Cabecera vs capa: misma clave en ambas
const DOBLE = 'y = 1\n[[capa]]\ntipo = "a"\ny = 2\n[[capa]]\ntipo = "b"\ny = 3\n';
igual(fijar(DOBLE, null, 'y', 9), 'y = 9\n[[capa]]\ntipo = "a"\ny = 2\n[[capa]]\ntipo = "b"\ny = 3\n', 'cabecera');
igual(fijar(DOBLE, 1, 'y', 9), 'y = 1\n[[capa]]\ntipo = "a"\ny = 2\n[[capa]]\ntipo = "b"\ny = 9\n', 'segunda capa');

// Editar el color de una línea de onda
const l = analizar(ONDA).capas[0].valores.lineas;
l[1].color = '#ff0000';
r = fijar(ONDA, 0, 'lineas', l);
igual(r.includes('lineas = [ { color = "#22d3ee", grosor = 1.8 }, { color = "#ff0000", grosor = 1.5 } ]\n'), true, 'color de línea');

// CRLF: no duplica claves y conserva el salto
const CRLF = ESTRELLAS.replace(/\n/g, '\r\n');
igual(analizar(CRLF), analizar(ESTRELLAS), 'análisis CRLF');
r = fijar(CRLF, 0, 'fps', 20);
igual(r.includes('fps = 20\r\nreordenar_cada'), true, 'CRLF reemplaza');
igual(r.split('fps =').length, 2, 'CRLF sin duplicados');
igual(r.replace(/\r\n/g, '').includes('\n'), false, 'CRLF conserva saltos');
igual(fijar(CRLF, 0, 'extra', 1).endsWith('reordenar_cada = 300\r\nextra = 1\r\n'), true, 'CRLF inserta');

// Valores multilínea
const MULTI = 'nombre = "m"\n[[capa]]\ntipo = "onda"\nlineas = [   # varias\n  { color = "#111111", grosor = 1 },\n  { color = "#222222", grosor = 2 }  # fin\n]\ny = 0.5\n';
igual(analizar(MULTI).capas[0].valores.lineas, [{color: '#111111', grosor: 1}, {color: '#222222', grosor: 2}], 'multilínea analiza');
igual(analizar(MULTI).capas[0].valores.y, 0.5, 'tras multilínea');
r = fijar(MULTI, 0, 'lineas', [{color: '#333333', grosor: 3}]);
igual(r, 'nombre = "m"\n[[capa]]\ntipo = "onda"\nlineas = [ { color = "#333333", grosor = 3 } ]\ny = 0.5\n', 'multilínea reemplaza bloque');
igual(fijar(MULTI, 0, 'z', 1).endsWith('y = 0.5\nz = 1\n'), true, 'inserta tras multilínea');
igual(analizar('[[capa]]\ntipo = "a"\nx = [1,\n').capas[0].valores.x, undefined, 'multilínea sin cerrar se ignora');

// Comillas simples
const SIMPLE = "nombre = 'Hola \"x\"'\n[[capa]]\ntipo = 'polvo'\ncolor = '#abcdef'  # c\n";
a = analizar(SIMPLE);
igual(a.cabecera.nombre, 'Hola "x"', 'string literal cabecera');
igual(a.capas[0].tipo, 'polvo', 'tipo literal');
igual(a.capas[0].valores.color, '#abcdef', 'color literal');
igual(fijar(SIMPLE, 0, 'color', '#000000').includes('color = "#000000"  # c'), true, 'reemplaza literal con comentario');
igual(analizar("[[capa]]\ntipo = 'a#b'  # real\n").capas[0].tipo, 'a#b', '# dentro de literal');

// Claves entre comillas
const QUOT = '[[capa]]\ntipo = "a"\n"y" = 1  # alto\n\'x\' = 2\n';
a = analizar(QUOT);
igual(a.capas[0].valores, {y: 1, x: 2}, 'claves entre comillas');
r = fijar(QUOT, 0, 'y', 7);
igual(r, '[[capa]]\ntipo = "a"\n"y" = 7  # alto\n\'x\' = 2\n', 'reemplaza clave entre comillas');
igual(r.split('y =').length, 1, 'sin clave duplicada');

if (fallos) { printerr(`${fallos} fallo(s)`); System.exit(1); }
print('escena-toml.test.js: OK');
