// Cálculo de la región visible del fondo, sin dependencias del Shell (probable aparte).
// Resta de rectángulos en JS: Mtk.Region de GNOME 51 no sirve desde GJS (get_rectangle y
// get_extents devuelven null).

export const MAX_RECTS = 256;
const TOL_PEGADO = 1; // px lógicos de holgura para considerar un marco pegado a un rect fijo

// Resta el rect `b` de cada rect de `lista` (todos {x0,y0,x1,y1}); el resultado es disjunto.
function restar(lista, b) {
    const out = [];
    for (const a of lista) {
        if (b.x1 <= a.x0 || b.x0 >= a.x1 || b.y1 <= a.y0 || b.y0 >= a.y1) { out.push(a); continue; }
        if (b.y0 > a.y0) out.push({x0: a.x0, y0: a.y0, x1: a.x1, y1: b.y0});
        if (b.y1 < a.y1) out.push({x0: a.x0, y0: b.y1, x1: a.x1, y1: a.y1});
        const y0 = Math.max(a.y0, b.y0), y1 = Math.min(a.y1, b.y1);
        if (b.x0 > a.x0) out.push({x0: a.x0, y0, x1: b.x0, y1});
        if (b.x1 < a.x1) out.push({x0: b.x1, y0, x1: a.x1, y1});
    }
    return out;
}

/**
 * Región del monitor que no tapan los `marcos` (rects lógicos {x,y,width,height}).
 * `mon`: rect lógico del monitor; `escala`: factor físico/lógico; `margen`: px lógicos que se
 * encogen los marcos por cada lado que queda dentro del monitor (esquinas redondeadas y bordes semitransparentes).
 * Devuelve el texto de la orden `visible`: 'todo', 'nada' o 'x,y,w,h;...' en píxeles físicos
 * relativos al monitor (redondeo hacia fuera, recortado a él).
 * `fijos`: rects lógicos opacos que se restan tal cual, sin margen (panel superior); solo cuentan
 * si al menos un marco tapa algo (sin ventanas la orden es 'todo').
 */
export function regionVisible(mon, escala, marcos, margen = 16, fijos = []) {
    let region = [{x0: mon.x, y0: mon.y, x1: mon.x + mon.width, y1: mon.y + mon.height}];
    let resta = false;
    const mx1 = mon.x + mon.width, my1 = mon.y + mon.height;
    for (const m of marcos) {
        // Recortar al monitor y encoger solo los lados que quedan estrictamente dentro de él:
        // los que tocan o pasan del borde no dejan ver el fondo (ventana maximizada, panel...).
        let x0 = m.x, y0 = m.y, x1 = m.x + m.width, y1 = m.y + m.height;
        // Un lado pegado a un rect fijo (panel) cuenta como pegado al borde: se extiende hasta
        // el lado opuesto del fijo, que se resta aparte, y no deja franja.
        let ex0 = x0, ey0 = y0, ex1 = x1, ey1 = y1;
        for (const f of fijos) {
            const fx1 = f.x + f.width, fy1 = f.y + f.height;
            const cruzaX = x0 < fx1 && x1 > f.x, cruzaY = y0 < fy1 && y1 > f.y;
            if (cruzaX && y0 >= f.y && y0 <= fy1 + TOL_PEGADO) ey0 = Math.min(ey0, f.y);
            if (cruzaX && y1 <= fy1 && y1 >= f.y - TOL_PEGADO) ey1 = Math.max(ey1, fy1);
            if (cruzaY && x0 >= f.x && x0 <= fx1 + TOL_PEGADO) ex0 = Math.min(ex0, f.x);
            if (cruzaY && x1 <= fx1 && x1 >= f.x - TOL_PEGADO) ex1 = Math.max(ex1, fx1);
        }
        x0 = ex0; y0 = ey0; x1 = ex1; y1 = ey1;
        if (x0 > mon.x) x0 += margen; else x0 = mon.x;
        if (y0 > mon.y) y0 += margen; else y0 = mon.y;
        if (x1 < mx1) x1 -= margen; else x1 = mx1;
        if (y1 < my1) y1 -= margen; else y1 = my1;
        if (x1 <= x0 || y1 <= y0) continue;
        region = restar(region, {x0, y0, x1, y1});
        resta = true;
    }
    if (!resta) return 'todo';
    for (const f of fijos) {
        const x0 = Math.max(f.x, mon.x), y0 = Math.max(f.y, mon.y);
        const x1 = Math.min(f.x + f.width, mx1), y1 = Math.min(f.y + f.height, my1);
        if (x1 > x0 && y1 > y0) region = restar(region, {x0, y0, x1, y1});
    }
    const n = region.length;
    if (n === 0) return 'nada';
    if (n > MAX_RECTS) return 'todo';
    const fw = Math.round(mon.width * escala);
    const fh = Math.round(mon.height * escala);
    const out = [];
    for (const r of region) {
        const x0 = Math.max(0, Math.floor((r.x0 - mon.x) * escala));
        const y0 = Math.max(0, Math.floor((r.y0 - mon.y) * escala));
        const x1 = Math.min(fw, Math.ceil((r.x1 - mon.x) * escala));
        const y1 = Math.min(fh, Math.ceil((r.y1 - mon.y) * escala));
        if (x1 > x0 && y1 > y0) out.push(`${x0},${y0},${x1 - x0},${y1 - y0}`);
    }
    return out.length ? out.join(';') : 'nada';
}
