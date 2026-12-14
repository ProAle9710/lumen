// Ejecutar: gjs -m gnome-extension/lumen@darkware/monitores.test.js
import System from 'system';
import {tituloRenderer, indiceRenderer, tamanoFisico, cadenaMonitores, textoOrden, ordenTamanos,
    pausaMonitores, MAX_MONITORES} from './monitores.js';

let fallos = 0;
function igual(a, b, msg) {
    const sa = JSON.stringify(a), sb = JSON.stringify(b);
    if (sa !== sb) { fallos++; printerr(`FALLO ${msg}: ${sa} != ${sb}`); }
}

// Títulos
igual(tituloRenderer(0), 'lumen-renderer', 'título 0');
igual(tituloRenderer(2), 'lumen-renderer-2', 'título 2');
igual(['lumen-renderer', 'lumen-renderer-1', 'lumen-renderer-12', 'lumen-renderer-', 'lumen-renderer-x',
    'xlumen-renderer', 'lumen-renderer-1a', '', null, undefined].map(indiceRenderer),
    [0, 1, 12, -1, -1, -1, -1, -1, -1, -1], 'índice desde título');
for (let i = 0; i < MAX_MONITORES; i++) igual(indiceRenderer(tituloRenderer(i)), i, `ida y vuelta ${i}`);

// Tamaños y cadena
igual(tamanoFisico({width: 1920, height: 1080}, 1), '1920x1080', 'tamaño ×1');
igual(tamanoFisico({width: 1280, height: 720}, 1.5), '1920x1080', 'tamaño ×1.5');
igual(tamanoFisico({width: 1280, height: 720}, 0), '1280x720', 'escala 0 -> 1');
igual(cadenaMonitores(['1920x1080', '1280x720']), '1920x1080,1280x720', 'cadena 2');
igual(cadenaMonitores(['1x1']), '1x1', 'cadena 1');
igual(cadenaMonitores(Array.from({length: 10}, (_, i) => `${i + 1}x1`)).split(',').length, MAX_MONITORES, 'recorte a 8');
igual(ordenTamanos(['1x1'], ['2x2']), 'tamano 2x2', 'tamano si 1->1');
igual(ordenTamanos(['1x1'], ['2x2', '3x3']), 'monitores 2x2,3x3', 'monitores 1->2');
igual(ordenTamanos(['1x1', '2x2'], ['1x1']), 'monitores 1x1', 'monitores 2->1');

// Órdenes
const mapa = obj => new Map(Object.entries(obj));
const multi = {total: 2, legado: false, primario: 0, visDesistido: false};
const uno = {total: 1, legado: false, primario: 0, visDesistido: false};
const legado = {total: 2, legado: true, primario: 1, visDesistido: false};
igual(textoOrden('g', mapa({g: true}), multi), 'pausa', 'global pausa');
igual(textoOrden('g', mapa({g: false, p0: true}), multi), 'sigue', 'global no mezcla p0 en multi');
igual(textoOrden('p1', mapa({p1: true}), multi), 'pausa 1', 'pausa monitor 1');
igual(textoOrden('p0', mapa({p0: false}), multi), 'sigue 0', 'sigue monitor 0');
igual(textoOrden('p2', mapa({p2: true}), multi), null, 'pausa fuera de rango');
igual(textoOrden('p1', mapa({}), multi), null, 'sin valor');
igual(textoOrden('v1', mapa({v1: '0,0,10,10'}), multi), 'visible 1 0,0,10,10', 'visible 1');
igual(textoOrden('v0', mapa({v0: 'todo'}), multi), 'visible 0 todo', 'visible 0 multi');
igual(textoOrden('v1', mapa({v1: 'nada'}), {...multi, visDesistido: true}), null, 'visible desistido');
// Un monitor: órdenes sin índice (compatibles con binarios antiguos)
igual(textoOrden('g', mapa({g: false, p0: true}), uno), 'pausa', '1 monitor: p0 se funde en pausa global');
igual(textoOrden('g', mapa({g: false, p0: false}), uno), 'sigue', '1 monitor: sigue');
igual(textoOrden('p0', mapa({p0: true}), uno), null, '1 monitor: sin pausa indexada');
igual(textoOrden('v0', mapa({v0: 'nada'}), uno), 'visible nada', '1 monitor: visible sin índice');
// Legado: el motor solo tiene el monitor principal (índice 1 del shell aquí)
igual(textoOrden('g', mapa({g: false, p1: true, p0: false}), legado), 'pausa', 'legado: usa la pausa del principal');
igual(textoOrden('g', mapa({g: false, p1: false, p0: true}), legado), 'sigue', 'legado: ignora el otro monitor');
igual(textoOrden('v1', mapa({v1: 'todo'}), legado), 'visible todo', 'legado: visible del principal');
igual(textoOrden('v0', mapa({v0: 'todo'}), legado), null, 'legado: el otro monitor no tiene lienzo');

// Pausa por monitor
const pm = (n, o) => pausaMonitores(n, o);
igual(pm(2, {}), [false, false], 'nada');
igual(pm(2, {fullscreenMon: [false, true]}), [false, true], 'pantalla completa en el 1');
igual(pm(2, {tapado: [true, false]}), [true, false], 'tapado el 0');
igual(pm(2, {ventanas: [{monitor: 1, fullscreen: true, tapa: false}], pausarMaximizada: false}), [false, true],
    'ventana fullscreen del 1 aun sin pausarMaximizada');
igual(pm(2, {ventanas: [{monitor: 0, fullscreen: false, tapa: true}]}), [true, false], 'maximizada en el 0');
igual(pm(2, {ventanas: [{monitor: 0, fullscreen: false, tapa: true}], pausarMaximizada: false}), [false, false],
    'maximizada sin opción');
igual(pm(2, {foco: {monitor: 1}, pausarConFoco: true}), [false, true], 'foco pausa solo su monitor');
igual(pm(2, {foco: {monitor: 1}, pausarConFoco: false}), [false, false], 'foco sin opción');
igual(pm(3, {ventanas: [{monitor: 5, fullscreen: true, tapa: true}]}), [false, false, false], 'monitor desconocido ignorado');

if (fallos) { printerr(`${fallos} fallo(s)`); System.exit(1); }
print('monitores.test.js: OK');
