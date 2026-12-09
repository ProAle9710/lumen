// Editor por líneas de escenas .toml de Lumen (puro, sin dependencias de gi).
// Conserva comentarios, orden y todo lo que no toca. No es un parser TOML completo:
// solo entiende `clave = valor` en una línea, cabecera y bloques [[capa]].

const RE_KV = /^(\s*)("[^"]+"|'[^']+'|[A-Za-z0-9_-]+)(\s*=\s*)(.*)$/;
const RE_NUM = /^[+-]?\d[\d_]*(\.\d+)?([eE][+-]?\d+)?/;
const RE_SALTO = /\r?\n/;

// Recorre una línea fuera de cadenas: posición del comentario (o fin) y balance de [ { frente a ] }.
function escanear(s) {
    let q = '', prof = 0;
    for (let i = 0; i < s.length; i++) {
        const c = s[i];
        if (q) {
            if (q === '"' && c === '\\') i++;
            else if (c === q) q = '';
        } else if (c === '"' || c === "'") q = c;
        else if (c === '#') return {corte: i, prof};
        else if (c === '[' || c === '{') prof++;
        else if (c === ']' || c === '}') prof--;
    }
    return {corte: s.length, prof};
}

// Separa «valor   # comentario» en [valor, cola] respetando comillas.
function dividir(resto) {
    const valor = resto.slice(0, escanear(resto).corte).trimEnd();
    return [valor, resto.slice(valor.length)];
}

function saltar(s, i) {
    while (i < s.length && /\s/.test(s[i])) i++;
    return i;
}

// Devuelve [valor, nuevoÍndice] o lanza si no se reconoce.
function valorEn(s, i) {
    i = saltar(s, i);
    const c = s[i];
    if (c === '"') {
        let out = '';
        for (i++; i < s.length; i++) {
            if (s[i] === '"') return [out, i + 1];
            if (s[i] === '\\') {
                const e = s[++i];
                if (e === 'n') out += '\n';
                else if (e === 't') out += '\t';
                else if (e === 'r') out += '\r';
                else if (e === 'u') { out += String.fromCharCode(parseInt(s.slice(i + 1, i + 5), 16)); i += 4; }
                else out += e;
            } else out += s[i];
        }
        throw new Error('cadena sin cerrar');
    }
    if (c === "'") {
        const fin = s.indexOf("'", i + 1);
        if (fin < 0) throw new Error('cadena sin cerrar');
        return [s.slice(i + 1, fin), fin + 1];
    }
    if (c === '[') {
        const arr = [];
        i = saltar(s, i + 1);
        while (s[i] !== ']') {
            const [v, j] = valorEn(s, i);
            arr.push(v);
            i = saltar(s, j);
            if (s[i] === ',') i = saltar(s, i + 1);
            else if (s[i] !== ']') throw new Error('array mal formado');
        }
        return [arr, i + 1];
    }
    if (c === '{') {
        const obj = {};
        i = saltar(s, i + 1);
        while (s[i] !== '}') {
            const m = /^[A-Za-z0-9_-]+/.exec(s.slice(i));
            if (!m) throw new Error('tabla mal formada');
            i = saltar(s, i + m[0].length);
            if (s[i] !== '=') throw new Error('tabla mal formada');
            const [v, j] = valorEn(s, i + 1);
            obj[m[0]] = v;
            i = saltar(s, j);
            if (s[i] === ',') i = saltar(s, i + 1);
            else if (s[i] !== '}') throw new Error('tabla mal formada');
        }
        return [obj, i + 1];
    }
    const resto = s.slice(i);
    if (/^true\b/.test(resto)) return [true, i + 4];
    if (/^false\b/.test(resto)) return [false, i + 5];
    const m = RE_NUM.exec(resto);
    if (m) {
        const n = Number(m[0].replace(/_/g, ''));
        if (Number.isFinite(n)) return [n, i + m[0].length];
    }
    throw new Error('valor no reconocido');
}

function parsearValor(txt) {
    try {
        const [v, i] = valorEn(txt, 0);
        return saltar(txt, i) === txt.length ? v : undefined;
    } catch (_e) {
        return undefined;
    }
}

// Clasifica cada línea: {sec: null|índice de capa|-1 (sección ajena), kv: {...}|null}.
// Un valor con [ o { sin cerrar ocupa varias líneas (kv.fin = última).
function recorrer(lineas) {
    const res = [];
    let sec = null, capas = -1;
    for (let i = 0; i < lineas.length; i++) {
        const l = lineas[i];
        const t = l.trim();
        if (/^\[\[\s*capa\s*\]\]/.test(t)) { sec = ++capas; res.push({sec, kv: null, cab: true}); continue; }
        if (t.startsWith('[')) { sec = -1; res.push({sec, kv: null, cab: true}); continue; }
        const m = t.startsWith('#') ? null : RE_KV.exec(l);
        if (!m) { res.push({sec, kv: null, cab: false}); continue; }
        let [vtxt, cola] = dividir(m[4]);
        let prof = escanear(m[4]).prof, fin = i;
        const vtxt1 = vtxt, cola1 = cola;
        while (prof > 0 && fin + 1 < lineas.length) {
            const r = lineas[++fin];
            const e = escanear(r);
            const util = r.slice(0, e.corte).trimEnd();
            vtxt += ' ' + util.trim();
            prof += e.prof;
            cola = r.slice(util.length);
        }
        if (prof > 0) { fin = i; vtxt = vtxt1; cola = cola1; }
        const raw = m[2];
        const clave = raw[0] === '"' || raw[0] === "'" ? raw.slice(1, -1) : raw;
        res.push({sec, kv: {clave, raw, pre: m[1], sep: m[3], vtxt, cola, fin, vlen: vtxt1.length}, cab: false});
        for (let k = i + 1; k <= fin; k++) res.push({sec, kv: null, cab: false, cont: true});
        i = fin;
    }
    return res;
}

export function analizar(texto) {
    const lineas = texto.split(RE_SALTO);
    const info = recorrer(lineas);
    const cabecera = {};
    const capas = [];
    for (const {sec, kv, cab} of info) {
        if (cab && typeof sec === 'number' && sec >= 0) capas[sec] = {tipo: '', valores: {}};
        if (!kv || sec === -1) continue;
        const v = parsearValor(kv.vtxt);
        if (v === undefined) continue;
        if (sec === null) cabecera[kv.clave] = v;
        else if (kv.clave === 'tipo') capas[sec].tipo = typeof v === 'string' ? v : '';
        else capas[sec].valores[kv.clave] = v;
    }
    return {cabecera, capas};
}

function formatearNumero(n) {
    if (Number.isInteger(n)) return String(n);
    let s = n.toFixed(4).replace(/0+$/, '');
    if (s.endsWith('.')) s += '0';
    return s;
}

export function formatear(v) {
    if (typeof v === 'number') return formatearNumero(v);
    if (typeof v === 'boolean') return v ? 'true' : 'false';
    if (typeof v === 'string')
        return `"${v.replace(/\\/g, '\\\\').replace(/"/g, '\\"').replace(/\n/g, '\\n').replace(/\t/g, '\\t').replace(/\r/g, '\\r')}"`;
    if (Array.isArray(v)) {
        if (v.length && v.every(x => x && typeof x === 'object' && !Array.isArray(x)))
            return `[ ${v.map(formatear).join(', ')} ]`;
        return `[${v.map(formatear).join(', ')}]`;
    }
    if (v && typeof v === 'object')
        return `{ ${Object.entries(v).map(([k, x]) => `${k} = ${formatear(x)}`).join(', ')} }`;
    throw new Error(`valor no serializable: ${v}`);
}

// capa = null → cabecera; número → índice de [[capa]]. Conserva el salto de línea (LF o CRLF).
export function fijar(texto, capa, clave, valor) {
    const salto = texto.includes('\r\n') ? '\r\n' : '\n';
    const lineas = texto.split(RE_SALTO);
    const info = recorrer(lineas);
    const objetivo = capa === null ? null : capa;
    let ultima = -1, cabeceraIdx = -1;
    for (let i = 0; i < lineas.length; i++) {
        const {sec, kv, cab} = info[i];
        if (sec !== objetivo) continue;
        if (cab) cabeceraIdx = i;
        if (!kv) continue;
        ultima = kv.fin;
        if (kv.clave !== clave) continue;
        const nuevo = formatear(valor);
        let cola = '';
        const resto = kv.cola.trimStart();
        if (resto.startsWith('#')) {
            const pad = kv.cola.length - resto.length;
            const espacios = kv.fin === i ? Math.max(1, pad + kv.vlen - nuevo.length) : Math.max(1, pad);
            cola = ' '.repeat(espacios) + resto;
        }
        lineas.splice(i, kv.fin - i + 1, `${kv.pre}${kv.raw}${kv.sep}${nuevo}${cola}`);
        return lineas.join(salto);
    }
    if (objetivo !== null && cabeceraIdx < 0) throw new Error(`la capa ${capa} no existe`);
    const nueva = `${clave} = ${formatear(valor)}`;
    lineas.splice(ultima >= 0 ? ultima + 1 : cabeceraIdx + 1, 0, nueva);
    return lineas.join(salto);
}
