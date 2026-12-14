// Lógica pura de varios monitores, sin dependencias del Shell (probable aparte con gjs).

export const MAX_MONITORES = 8;       // como MAX_LIENZOS del motor
const BASE = 'lumen-renderer';
const RE_TITULO = /^lumen-renderer(?:-(\d+))?$/;

/** Título de la ventana del motor para el monitor `i` (0 = `lumen-renderer`). */
export function tituloRenderer(i) {
    return i === 0 ? BASE : `${BASE}-${i}`;
}

/** Índice de monitor de un título de ventana del motor, o -1 si no es una ventana del motor. */
export function indiceRenderer(titulo) {
    const m = typeof titulo === 'string' ? RE_TITULO.exec(titulo) : null;
    if (!m) return -1;
    return m[1] === undefined ? 0 : Number(m[1]);
}

/** Tamaño físico 'WxH': geometría lógica × escala. */
export function tamanoFisico(g, escala) {
    const e = escala || 1;
    return `${Math.round(g.width * e)}x${Math.round(g.height * e)}`;
}

/** Lista de tamaños 'WxH' recortada al máximo del motor. */
export function recortarTamanos(lista) {
    return lista.slice(0, MAX_MONITORES);
}

/** Argumento de `--monitor` / orden `monitores`: 'WxH[,WxH...]'. */
export function cadenaMonitores(lista) {
    return recortarTamanos(lista).join(',');
}

/**
 * Texto de la orden de socket para una clave de estado deseado, o null si no hay nada que enviar.
 * Claves: 'g' (pausa global), 'p<i>' (pausa del monitor i), 'v<i>' (región visible del monitor i);
 * `i` es el índice de monitor del shell.
 * `deseado`: Map clave -> valor (bool para g/p, texto de región para v).
 * `ctx`: {total, legado, primario, visDesistido}. En modo «simple» (un solo monitor o motor
 * antiguo sin multimonitor) solo se usan las órdenes sin índice, compatibles con cualquier
 * versión; en modo legado el índice 0 del motor es el monitor principal del shell.
 */
export function textoOrden(clave, deseado, ctx) {
    const v = deseado.get(clave);
    const simple = ctx.legado || ctx.total === 1;
    const idx = i => ctx.legado ? (i === ctx.primario ? 0 : -1) : (i < ctx.total ? i : -1);
    if (clave === 'g') {
        if (v === undefined) return null;
        const p0 = deseado.get(`p${ctx.legado ? ctx.primario : 0}`) === true;
        return (simple ? (v || p0) : v) ? 'pausa' : 'sigue';
    }
    if (v === undefined) return null;
    const i = Number(clave.slice(1));
    const e = idx(i);
    if (e < 0) return null;
    if (clave[0] === 'p') {
        if (simple) return null;
        return `${v ? 'pausa' : 'sigue'} ${e}`;
    }
    if (clave[0] === 'v') {
        if (ctx.visDesistido) return null;
        if (simple) return e === 0 ? `visible ${v}` : null;
        return `visible ${e} ${v}`;
    }
    return null;
}

/** Orden para igualar los tamaños del motor: `tamano WxH` si ambos son de 1 monitor, si no `monitores ...`. */
export function ordenTamanos(actuales, deseados) {
    if (actuales.length === 1 && deseados.length === 1) return `tamano ${deseados[0]}`;
    return `monitores ${cadenaMonitores(deseados)}`;
}

/**
 * Pausa propia de cada monitor (sin contar las pausas globales).
 * `ventanas`: [{monitor, fullscreen, tapa}] ya filtradas (visibles, no del motor, en el espacio de
 * trabajo activo): `fullscreen` = a pantalla completa, `tapa` = maximizada o que cubre el monitor
 * (solo ventanas normales). `foco`: {monitor} de la ventana enfocada que cuenta, o null.
 * `tapado[i]`: la región visible de i es `nada`. `fullscreenMon[i]`: Mutter dice que i está a pantalla completa.
 */
export function pausaMonitores(n, {ventanas = [], foco = null, tapado = [], fullscreenMon = [],
    pausarConFoco = false, pausarMaximizada = true} = {}) {
    const out = [];
    for (let i = 0; i < n; i++) {
        let p = !!tapado[i] || !!fullscreenMon[i];
        if (!p) p = ventanas.some(w => w.monitor === i && w.fullscreen);
        if (!p && pausarConFoco && foco && foco.monitor === i) p = true;
        if (!p && pausarMaximizada) p = ventanas.some(w => w.monitor === i && (w.tapa || w.fullscreen));
        out.push(p);
    }
    return out;
}
