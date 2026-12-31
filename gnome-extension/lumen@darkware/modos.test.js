// gjs -m modos.test.js — la tabla de modos debe coincidir con el código del motor y las escenas.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import {MODOS, buscarModo} from './modos.js';
import {analizar} from './escena-toml.js';

const raiz = Gio.File.new_for_uri(import.meta.url).get_parent().get_parent().get_parent().get_path();
const leer = r => new TextDecoder().decode(GLib.file_get_contents(`${raiz}/${r}`)[1]);
const afirmar = (c, m) => { if (!c) throw new Error(m); };
const ASCII = 'crates/lumen-core/src/capa/ascii';

const motor = [...leer(`${ASCII}/mod.rs`).matchAll(/"(\w+)" => \w+::CLAVES/g)].map(m => m[1]).sort();
afirmar(motor.length > 0, 'no se encontraron los modos del motor');
afirmar(motor.join() === MODOS.map(m => m.id).sort().join(), `modos distintos: motor ${motor}`);

for (const {id, params} of MODOS) {
    const fuente = leer(`${ASCII}/${id}.rs`);
    const claves = [.../CLAVES: &\[&str\] = &\[([^\]]*)\]/.exec(fuente)[1].matchAll(/"(\w+)"/g)].map(m => m[1]);
    for (const p of params) {
        afirmar(claves.includes(p.clave), `${id}: el motor no conoce «${p.clave}»`);
        const llamada = new RegExp(`(?:num|entero)_rango\\(\\s*p,\\s*"${p.clave}",\\s*([^,]+),\\s*([^,]+),\\s*([^,]+),`).exec(fuente);
        if (p.clase === 'centro') {
            const c = /centro\(p, \(([\d.]+), ([\d.]+)\)/.exec(fuente).slice(1).map(Number);
            afirmar(c.join() === p.def.join(), `${id}.centro: defecto ${p.def}, el motor usa ${c}`);
        }
        if (p.clase !== 'real' && p.clase !== 'entero') continue;
        afirmar(llamada, `${id}.${p.clave}: no se encontró su rango en el motor`);
        const [def, min, max] = llamada.slice(1).map(Number);
        afirmar(min === p.min && max === p.max, `${id}.${p.clave}: rango ${p.min}–${p.max}, el motor usa ${min}–${max}`);
        afirmar(Number.isNaN(def) || def === p.def, `${id}.${p.clave}: defecto ${p.def}, el motor usa ${def}`);
    }
}

// Cada ajuste de las escenas de ejemplo se puede editar (salvo la rampa de caracteres).
const COMUNES = ['modo', 'escala', 'color', 'brillo', 'fps', 'rampa'];
const dir = Gio.File.new_for_path(`${raiz}/escenas`).enumerate_children('standard::name', 0, null);
for (let i; (i = dir.next_file(null));) {
    for (const {tipo, valores} of analizar(leer(`escenas/${i.get_name()}`)).capas) {
        if (tipo !== 'ascii') continue;
        const claves = buscarModo(valores.modo).params.map(p => p.clave);
        for (const k of Object.keys(valores))
            afirmar(COMUNES.includes(k) || claves.includes(k), `${i.get_name()}: «${k}» no se puede editar`);
    }
}
print('modos.test.js: OK');
