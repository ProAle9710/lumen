// Subconjunto plano de TOML (clave = valor) para config.toml de Lumen.
// Todo lo que haya desde la primera cabecera de tabla ([monitores]...) se conserva literal.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const RE_TABLA = /^\s*\[/;
const RE_CLAVE = /^(\s*)([A-Za-z0-9_-]+)(\s*=\s*)(.*)$/;

/** Marca un número para escribirlo siempre como float (1 -> 1.0). */
export function flotante(n) {
    return {__flotante: n};
}

const MAX_BYTES = 64 * 1024;

function leerTexto(path) {
    try {
        const info = Gio.File.new_for_path(path).query_info('standard::type,standard::size', Gio.FileQueryInfoFlags.NONE, null);
        if (info.get_file_type() !== Gio.FileType.REGULAR || info.get_size() > MAX_BYTES) return '';

        const [ok, bytes] = GLib.file_get_contents(path);
        return ok ? new TextDecoder().decode(bytes) : '';
    } catch (e) {
        return '';
    }
}

// Separa el valor del comentario final; devuelve [valorCrudo, resto].
function partirValor(s) {
    s = s.trimStart();
    const q = s[0];
    if (q === '"' || q === "'") {
        let i = 1;
        while (i < s.length) {
            if (q === '"' && s[i] === '\\') { i += 2; continue; }
            if (s[i] === q) break;
            i++;
        }
        return [s.slice(0, i + 1), s.slice(i + 1)];
    }
    const h = s.indexOf('#');
    if (h < 0) return [s.trimEnd(), ''];
    const crudo = s.slice(0, h).trimEnd();
    return [crudo, s.slice(crudo.length)];
}

function parsearValor(crudo) {
    if (crudo.startsWith('"')) {
        const cuerpo = crudo.slice(1, -1);
        return cuerpo.replace(/\\(u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|.)/g, (_m, c) => {
            switch (c[0]) {
            case 'n': return '\n';
            case 't': return '\t';
            case 'r': return '\r';
            case 'b': return '\b';
            case 'f': return '\f';
            case 'u': case 'U': return String.fromCodePoint(parseInt(c.slice(1), 16));
            default: return c;
            }
        });
    }
    if (crudo.startsWith("'")) return crudo.slice(1, -1);
    if (crudo === 'true') return true;
    if (crudo === 'false') return false;
    const n = Number(crudo.replace(/_/g, ''));
    if (crudo !== '' && !Number.isNaN(n)) return n;
    return crudo;
}

function esFloatCrudo(crudo) {
    return /^[+-]?\d[\d_]*(\.\d+([eE][+-]?\d+)?|[eE][+-]?\d+)$/.test(crudo) || /^[+-]?(inf|nan)$/.test(crudo);
}

function escaparCadena(s) {
    let out = '"';
    for (const ch of s) {
        const c = ch.codePointAt(0);
        if (ch === '\\') out += '\\\\';
        else if (ch === '"') out += '\\"';
        else if (ch === '\n') out += '\\n';
        else if (ch === '\t') out += '\\t';
        else if (ch === '\r') out += '\\r';
        else if (c < 0x20 || c === 0x7f) out += '\\u' + c.toString(16).padStart(4, '0');
        else out += ch;
    }
    return out + '"';
}

function serializar(valor, crudoPrevio) {
    let v = valor, forzarFloat = false;
    if (v !== null && typeof v === 'object' && '__flotante' in v) {
        v = v.__flotante;
        forzarFloat = true;
    }
    if (typeof v === 'string') return escaparCadena(v);
    if (typeof v === 'boolean') return v ? 'true' : 'false';
    if (typeof v === 'number') {
        if (!Number.isFinite(v)) throw new Error(`toml: número no finito: ${v}`);
        const s = String(v);
        if (Number.isInteger(v) && (forzarFloat || (crudoPrevio !== undefined && esFloatCrudo(crudoPrevio))))
            return s + '.0';
        return s;
    }
    throw new Error(`toml: tipo no soportado: ${typeof v}`);
}

// Índice de la primera línea de tabla (o lines.length).
function finPlano(lines) {
    const i = lines.findIndex(l => RE_TABLA.test(l));
    return i < 0 ? lines.length : i;
}

/** Lee las claves planas (antes de la primera tabla). Falta el archivo -> {}. */
export function leer(path) {
    const lines = leerTexto(path).split('\n');
    const obj = {};
    for (const l of lines.slice(0, finPlano(lines))) {
        if (/^\s*(#|$)/.test(l)) continue;
        const m = RE_CLAVE.exec(l);
        if (!m) continue;
        obj[m[2]] = parsearValor(partirValor(m[4])[0]);
    }
    return obj;
}

/** Escribe obj en las claves planas conservando comentarios, claves desconocidas y la cola desde la primera tabla. */
export function escribir(path, obj) {
    const texto = leerTexto(path);
    const lines = texto === '' ? [] : texto.split('\n');
    const n = finPlano(lines);
    const cabeza = lines.slice(0, n);
    const cola = lines.slice(n);
    const hechas = new Set();

    for (let i = 0; i < cabeza.length; i++) {
        const m = RE_CLAVE.exec(cabeza[i]);
        if (!m || /^\s*#/.test(cabeza[i]) || !(m[2] in obj)) continue;
        const [crudo, resto] = partirValor(m[4]);
        cabeza[i] = `${m[1]}${m[2]}${m[3]}${serializar(obj[m[2]], crudo)}${resto}`;
        hechas.add(m[2]);
    }
    const nuevas = Object.keys(obj).filter(k => !hechas.has(k)).map(k => `${k} = ${serializar(obj[k])}`);
    if (nuevas.length) {
        // Insertar tras la última línea no vacía de la cabeza.
        let fin = cabeza.length;
        while (fin > 0 && cabeza[fin - 1].trim() === '') fin--;
        cabeza.splice(fin, 0, ...nuevas);
    }
    let salida = cabeza.join('\n');
    if (cola.length) {
        if (!salida.endsWith('\n') && salida !== '') salida += '\n';
        // Línea en blanco separadora solo si la cabeza no termina ya en blanco.
        const huboBlancos = cabeza.length && cabeza[cabeza.length - 1].trim() === '';
        if (salida !== '' && !huboBlancos && nuevas.length) salida += '\n';
        salida += cola.join('\n');
    } else if (salida !== '' && !salida.endsWith('\n')) {
        salida += '\n';
    }
    GLib.mkdir_with_parents(GLib.path_get_dirname(path), 0o755);
    GLib.file_set_contents(path, salida);
}
