// Ejecutar: gjs -m gnome-extension/lumen@darkware/region.test.js
import System from 'system';
import {regionVisible, MAX_RECTS} from './region.js';

let fallos = 0;
function igual(a, b, msg) {
    const sa = JSON.stringify(a), sb = JSON.stringify(b);
    if (sa !== sb) { fallos++; printerr(`FALLO ${msg}: ${sa} != ${sb}`); }
}

const marco = (x, y, width, height) => ({x, y, width, height});
const mon = {x: 0, y: 0, width: 1920, height: 1080};
const rects = s => s.split(';').map(r => r.split(',').map(Number));

// Píxeles físicos pintados (conjunto 'x,y') según el texto de la orden.
function pintados(s) {
    const set = new Set();
    for (const [x, y, w, h] of rects(s))
        for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) set.add(`${i},${j}`);
    return set;
}

// Esperado: píxel físico visible si toca alguna celda lógica (entera) no tapada por los marcos.
function esperados(m, escala, marcos) {
    const set = new Set();
    const tapada = (cx, cy) => marcos.some(f => cx >= f.x && cx < f.x + f.width && cy >= f.y && cy < f.y + f.height);
    const fw = Math.round(m.width * escala), fh = Math.round(m.height * escala);
    for (let py = 0; py < fh; py++) for (let px = 0; px < fw; px++) {
        const cx0 = Math.floor(px / escala), cx1 = Math.ceil((px + 1) / escala);
        const cy0 = Math.floor(py / escala), cy1 = Math.ceil((py + 1) / escala);
        let vis = false;
        for (let cy = cy0; cy < Math.min(cy1, m.height) && !vis; cy++) for (let cx = cx0; cx < Math.min(cx1, m.width) && !vis; cx++)
            if (!tapada(m.x + cx, m.y + cy)) vis = true;
        if (vis) set.add(`${px},${py}`);
    }
    return set;
}
function mismo(a, b) {
    if (a.size !== b.size) return false;
    for (const k of a) if (!b.has(k)) return false;
    return true;
}

// 1. Sin ventanas -> todo.
igual(regionVisible(mon, 1, []), 'todo', 'sin ventanas');

// 2. Ventana que cubre todo (o la excede) -> nada.
igual(regionVisible(mon, 1, [marco(0, 0, 1920, 1080)]), 'nada', 'ventana maximizada');
igual(regionVisible(mon, 1, [marco(-50, -50, 2100, 1300)]), 'nada', 'ventana mayor que el monitor');
igual(regionVisible(mon, 2, [marco(0, 0, 1920, 1080)]), 'nada', 'maximizada a escala 2');

// 3. Ventana centrada: cuatro rectángulos (arriba, abajo, izquierda, derecha).
igual(regionVisible(mon, 1, [marco(480, 270, 960, 540)], 0),
    '0,0,1920,270;0,810,1920,270;0,270,480,540;1440,270,480,540', 'centrada sin margen');
igual(regionVisible(mon, 1, [marco(480, 270, 960, 540)], 16),
    '0,0,1920,286;0,794,1920,286;0,286,496,508;1424,286,496,508', 'centrada con margen 16');
// Margen por defecto = 16.
igual(regionVisible(mon, 1, [marco(480, 270, 960, 540)]), regionVisible(mon, 1, [marco(480, 270, 960, 540)], 16), 'margen por defecto');

// 4. Ventana pegada a un borde: no se encoge por ese lado.
igual(regionVisible(mon, 1, [marco(0, 0, 960, 1080)], 16), '944,0,976,1080', 'mitad izquierda (lados en borde sin margen)');
// Ventana más estrecha que 2*margen: se ignora.
igual(regionVisible(mon, 1, [marco(100, 100, 20, 500)], 16), 'todo', 'ventana más fina que el margen');

// 5. Ventanas solapadas: comparación píxel a píxel con el cálculo de referencia.
{
    const m = {x: 0, y: 0, width: 200, height: 120};
    const f = [marco(20, 10, 100, 60), marco(80, 40, 100, 70), marco(0, 90, 50, 30)];
    const r = regionVisible(m, 1, f, 0);
    igual(mismo(pintados(r), esperados(m, 1, f)), true, 'solapadas: cobertura exacta');
    // Rectángulos disjuntos: suma de áreas == píxeles distintos.
    const area = rects(r).reduce((s, [, , w, h]) => s + w * h, 0);
    igual(area, pintados(r).size, 'solapadas: rectángulos disjuntos');
    // Una ventana dentro de otra no cambia nada.
    igual(regionVisible(m, 1, [marco(20, 10, 100, 60), marco(30, 20, 40, 20)], 0), regionVisible(m, 1, [marco(20, 10, 100, 60)], 0), 'ventana contenida en otra');
}

// 6. Ventana parcialmente fuera del monitor: se recorta; lo que sale no resta nada.
igual(regionVisible(mon, 1, [marco(-300, 100, 900, 400)], 0), '0,0,1920,100;0,500,1920,580;600,100,1320,400', 'sale por la izquierda');
igual(regionVisible(mon, 1, [marco(1500, 800, 800, 600)], 0), '0,0,1920,800;0,800,1500,280', 'sale por abajo-derecha');
igual(regionVisible(mon, 1, [marco(2000, 0, 500, 500)], 0), 'todo', 'totalmente fuera');
// Con margen, el lado que queda fuera no se encoge.
igual(regionVisible(mon, 1, [marco(-300, 100, 900, 400)], 16), '0,0,1920,116;0,484,1920,596;584,116,1336,368', 'sale por la izquierda con margen');

// 7. Escala fraccionaria y entera: sin franjas sin pintar por redondeo.
for (const escala of [1.25, 1.5, 2]) {
    const m = {x: 0, y: 0, width: 101, height: 67};
    const f = [marco(11, 7, 33, 21), marco(30, 20, 41, 30), marco(61, 3, 40, 9)];
    const r = regionVisible(m, escala, f, 0);
    igual(mismo(pintados(r), esperados(m, escala, f)), true, `escala ${escala}: cobertura exacta`);
}
igual(regionVisible(mon, 2, [marco(480, 270, 960, 540)], 0),
    '0,0,3840,540;0,1620,3840,540;0,540,960,1080;2880,540,960,1080', 'centrada a escala 2');
igual(regionVisible({x: 0, y: 0, width: 1000, height: 800}, 1.25, [marco(101, 0, 200, 800)], 0),
    '0,0,127,1000;376,0,874,1000', 'escala 1.25: borde fraccionario redondeado hacia fuera');

// 8. Monitor con origen distinto de 0,0 (coordenadas globales -> relativas al monitor).
{
    const m2 = {x: 1920, y: 100, width: 1280, height: 720};
    igual(regionVisible(m2, 1, [marco(1920 + 320, 100 + 180, 640, 360)], 0),
        '0,0,1280,180;0,540,1280,180;0,180,320,360;960,180,320,360', 'origen (1920,100)');
    igual(regionVisible(m2, 1, [marco(0, 0, 1920, 1080)], 0), 'todo', 'ventana en otro monitor no afecta');
    igual(regionVisible(m2, 1, [marco(1920, 100, 1280, 720)]), 'nada', 'maximizada en monitor secundario');
    const m3 = {x: -1280, y: -200, width: 1280, height: 720};
    igual(regionVisible(m3, 1, [marco(-1280, -200, 640, 720)], 0), '640,0,640,720', 'origen negativo');
    const f = [marco(1990, 130, 300, 200), marco(2200, 250, 400, 300)];
    const rr = regionVisible(m2, 2, f, 0);
    igual(mismo(pintados(rr), esperados(m2, 2, f)), true, 'origen distinto con escala 2: cobertura exacta');
}

// 9. Tope de rectángulos: demasiados -> 'todo'.
{
    const muchas = [];
    for (let j = 0; j < 16; j++) for (let i = 0; i < 16; i++) muchas.push(marco(20 + i * 22, 20 + j * 22, 10, 10));
    const r = regionVisible({x: 0, y: 0, width: 400, height: 400}, 1, muchas, 0);
    igual(r, 'todo', `más de ${MAX_RECTS} rectángulos -> todo`);
    const pocas = muchas.slice(0, 10);
    const r2 = regionVisible({x: 0, y: 0, width: 400, height: 400}, 1, pocas, 0);
    igual(r2 !== 'todo' && r2 !== 'nada' && rects(r2).length <= MAX_RECTS, true, 'pocas ventanas bajo el tope');
}

// 10. Panel fijo: una ventana maximizada bajo el panel deja 'nada'; sin ventanas, 'todo'.
{
    const panel = marco(0, 0, 1920, 32);
    igual(regionVisible(mon, 1, [marco(0, 32, 1920, 1048)], 16, [panel]), 'nada', 'maximizada + panel -> nada');
    igual(regionVisible(mon, 1, [marco(0, 32, 1920, 1048)], 16), '0,0,1920,48', 'maximizada sin panel -> franja');
    igual(regionVisible(mon, 1, [], 16, [panel]), 'todo', 'sin ventanas -> todo');
    igual(regionVisible(mon, 1, [marco(100, 100, 400, 300)], 16, [panel]) !== 'nada', true, 'ventana pequeña no da nada');
}

if (fallos) { printerr(`${fallos} fallo(s)`); System.exit(1); }
print('region.test.js: OK');
