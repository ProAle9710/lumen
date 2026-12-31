// Ventana de opciones de Lumen (GNOME 51, ESM). Cada cambio escribe config.toml al instante.
import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {leer, escribir, flotante} from './toml.js';
import {analizar, fijar} from './escena-toml.js';
import {MODOS, buscarModo} from './modos.js';

const ORDENES = ['alfabetico', 'aleatorio'];

function rutaConfig() {
    return GLib.build_filenamev([GLib.get_user_config_dir(), 'lumen', 'config.toml']);
}

function expandir(ruta) {
    if (ruta === '~') return GLib.get_home_dir();
    if (ruta.startsWith('~/')) return GLib.build_filenamev([GLib.get_home_dir(), ruta.slice(2)]);
    return ruta;
}

function leerConfig() {
    try {
        return leer(rutaConfig());
    } catch (e) {
        console.warn(`Lumen: no se pudo leer config.toml: ${e.message}`);
        return {};
    }
}

function guardar(cambios) {
    GLib.mkdir_with_parents(GLib.path_get_dirname(rutaConfig()), 0o755);
    const actual = leerConfig();
    escribir(rutaConfig(), {...actual, ...cambios});
}

function enviarSiguiente(cb) {
    const ruta = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'lumen.sock']);
    const cancel = new Gio.Cancellable();
    const t = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 2000, () => { cancel.cancel(); return GLib.SOURCE_REMOVE; });
    const fin = ok => { GLib.source_remove(t); cb(ok); };
    new Gio.SocketClient().connect_async(new Gio.UnixSocketAddress({path: ruta}), cancel, (c, res) => {
        let conn;
        try {
            conn = c.connect_finish(res);
        } catch (_e) { fin(false); return; }
        conn.get_output_stream().write_all_async(new TextEncoder().encode('siguiente\n'),
            GLib.PRIORITY_DEFAULT, cancel, (o, r2) => {
                try { o.write_all_finish(r2); } catch (_e) { conn.close(null); fin(false); return; }
                const inp = new Gio.DataInputStream({base_stream: conn.get_input_stream()});
                inp.read_line_async(GLib.PRIORITY_DEFAULT, cancel, (i, r3) => {
                    let ok = true;
                    try { i.read_line_finish_utf8(r3); } catch (_e) { ok = false; }
                    try { conn.close(null); } catch (_e) { /* ya cerrada */ }
                    fin(ok);
                });
            });
    });
}

// Escenas de usuario si existen; si no, las del sistema (RPM).
const CARPETA_USUARIO = '~/.local/share/lumen/escenas';
const CARPETA_SISTEMA = '/usr/share/lumen/escenas';
const LIMITE_ESCENA = 256 * 1024;
const ANTIRREBOTE_MS = 300;
const TIPOS = {estrellas: 'Estrellas', onda: 'Onda', polvo: 'Polvo', ascii: 'ASCII', svg: 'Imagen SVG'};
const FPS_DEFECTO = {estrellas: 4, onda: 10, polvo: 6, ascii: 10};

function carpetaDefecto() {
    const u = expandir(CARPETA_USUARIO);
    return GLib.file_test(u, GLib.FileTest.IS_DIR) ? u : CARPETA_SISTEMA;
}

function carpetaEscenas() {
    const c = leerConfig().carpeta;
    return expandir(typeof c === 'string' && c ? c : carpetaDefecto());
}

function listarEscenas(carpeta) {
    const nombres = [];
    try {
        const en = Gio.File.new_for_path(carpeta).enumerate_children('standard::name,standard::type', Gio.FileQueryInfoFlags.NONE, null);
        let info;
        while ((info = en.next_file(null)) !== null) {
            const n = info.get_name();
            if (n.endsWith('.toml') && info.get_file_type() !== Gio.FileType.DIRECTORY) nombres.push(n);
        }
    } catch (_e) { /* carpeta inexistente o ilegible: lista vacía */ }
    return nombres.sort((a, b) => a.localeCompare(b));
}

function leerEscena(ruta) {
    const [, bytes] = Gio.File.new_for_path(ruta).load_contents(null);
    if (bytes.length > LIMITE_ESCENA) throw new Error('el archivo supera 256 KiB');
    return new TextDecoder('utf-8', {fatal: true, ignoreBOM: true}).decode(bytes);
}

function rgbaAHex(rgba) {
    const c = x => Math.round(Math.min(1, Math.max(0, x)) * 255).toString(16).padStart(2, '0');
    return `#${c(rgba.red)}${c(rgba.green)}${c(rgba.blue)}`;
}

function hexARgba(hex) {
    const rgba = new Gdk.RGBA();
    if (!rgba.parse(typeof hex === 'string' ? hex : '#ffffff')) rgba.parse('#ffffff');
    return rgba;
}

// Escribe los cambios pendientes de cada escena con antirrebote, releyendo el archivo antes de escribir.
class GuardaEscenas {
    constructor(window) {
        this._window = window;
        this._pend = new Map(); // ruta -> {timeout, cambios: Map}
    }

    programar(ruta, capa, clave, valor, tipo = null) {
        let p = this._pend.get(ruta);
        if (!p) { p = {timeout: 0, cambios: new Map()}; this._pend.set(ruta, p); }
        p.cambios.set(`${capa}:${clave}`, {capa, clave, valor, tipo});
        if (p.timeout) GLib.source_remove(p.timeout);
        p.timeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ANTIRREBOTE_MS, () => {
            p.timeout = 0;
            this._volcar(ruta);
            return GLib.SOURCE_REMOVE;
        });
    }

    _volcar(ruta) {
        const p = this._pend.get(ruta);
        if (!p || p.cambios.size === 0) return;
        if (p.timeout) { GLib.source_remove(p.timeout); p.timeout = 0; }
        const cambios = [...p.cambios.values()];
        p.cambios.clear();
        const nombre = GLib.path_get_basename(ruta);
        try {
            let texto = leerEscena(ruta);
            const {capas} = analizar(texto);
            if (cambios.some(c => c.capa !== null && capas[c.capa]?.tipo !== c.tipo)) {
                this._window.add_toast(new Adw.Toast({title: 'La escena cambió fuera de la ventana; vuelve a abrirla'}));
                return;
            }
            for (const c of cambios) texto = fijar(texto, c.capa, c.clave, c.valor);
            Gio.File.new_for_path(ruta).replace_contents(new TextEncoder().encode(texto), null, false,
                Gio.FileCreateFlags.NONE, null);
        } catch (e) {
            this._window.add_toast(new Adw.Toast({title: `No se pudo guardar ${nombre}: ${e.message}`}));
        }
    }

    volcarTodo() {
        for (const ruta of [...this._pend.keys()]) this._volcar(ruta);
    }
}

// Selector de modo de una capa `ascii` y los ajustes propios del modo; al cambiarlo se rehacen.
function filasModo(exp, v, fijarValor, spin) {
    const redondeo = x => Math.round(x * 1e4) / 1e4;
    const num = (x, d) => typeof x === 'number' && Number.isFinite(x) ? x : d;
    const guardar = (clave, valor) => { v[clave] = valor; fijarValor(clave, valor); };
    let propias = [];
    const anadir = f => { propias.push(f); exp.add_row(f); };

    const filaParam = p => {
        if (p.clase === 'real' || p.clase === 'entero') {
            const enteros = p.clase === 'entero';
            spin(anadir, p.titulo, null, p.min, p.max, p.paso, num(v[p.clave], p.def), enteros ? 0 : 2,
                x => guardar(p.clave, enteros ? Math.round(x) : redondeo(x)));
        } else if (p.clase === 'si') {
            const fila = new Adw.SwitchRow({title: p.titulo, active: typeof v[p.clave] === 'boolean' ? v[p.clave] : p.def});
            fila.connect('notify::active', () => guardar(p.clave, fila.active));
            anadir(fila);
        } else if (p.clase === 'opcion') {
            const valores = p.opciones.map(o => o[0]);
            const fila = new Adw.ComboRow({title: p.titulo, model: Gtk.StringList.new(p.opciones.map(o => o[1]))});
            fila.selected = Math.max(0, valores.indexOf(valores.includes(v[p.clave]) ? v[p.clave] : p.def));
            fila.connect('notify::selected', () => guardar(p.clave, valores[fila.selected] ?? p.def));
            anadir(fila);
        } else {
            // `centro` = [x, y] independientes; `par` = [mín, máx], que no se cruzan.
            const esCentro = p.clase === 'centro';
            const [min, max, paso] = esCentro ? [0, 1, 0.01] : [p.min, p.max, p.paso];
            const act = v[p.clave];
            const ini = Array.isArray(act) && act.length === 2 && act.every(x => Number.isFinite(x) && (!esCentro || (x >= 0 && x <= 1))) ? act : p.def;
            const guardarPar = () => guardar(p.clave, [redondeo(a.value), redondeo(b.value)]);
            const a = spin(anadir, esCentro ? 'Centro: horizontal' : p.titMin, null, min, max, paso, ini[0], 2, () => {
                if (!esCentro && a.value > b.value) b.value = a.value;
                guardarPar();
            });
            const b = spin(anadir, esCentro ? 'Centro: vertical' : p.titMax, null, min, max, paso, ini[1], 2, () => {
                if (!esCentro && b.value < a.value) a.value = b.value;
                guardarPar();
            });
        }
    };
    const rehacer = id => {
        for (const f of propias) exp.remove(f);
        propias = [];
        for (const p of buscarModo(id)?.params ?? []) filaParam(p);
    };

    // Un modo que esta ventana no conozca (motor más nuevo) se muestra tal cual, sin tocarlo.
    const actual = v.modo ?? 'campo';
    const ids = MODOS.map(m => m.id), titulos = MODOS.map(m => m.titulo);
    if (!ids.includes(actual)) { ids.push(actual); titulos.push(String(actual)); }
    const fila = new Adw.ComboRow({title: 'Modo', model: Gtk.StringList.new(titulos)});
    fila.selected = ids.indexOf(actual);
    let modo = actual;
    const memoria = new Map(); // modo -> valores que tenía al dejarlo
    fila.connect('notify::selected', () => {
        const id = ids[fila.selected];
        if (id === undefined || id === modo) return;
        // Una clave puede significar otra cosa en cada modo (`velocidad`, `cambio`): al cambiar se
        // pone lo que tenía en ese modo o su valor por defecto, no el del modo anterior.
        memoria.set(modo, {...v});
        const previo = memoria.get(id) ?? {};
        guardar('modo', id);
        for (const p of buscarModo(id)?.params ?? [])
            if (p.clave in v) guardar(p.clave, previo[p.clave] ?? p.def);
        modo = id;
        rehacer(id);
    });
    exp.add_row(fila);
    rehacer(actual);
}

function construirGrupoEscena(guarda, ruta, nombreArchivo, texto) {
    const {cabecera, capas} = analizar(texto);
    const num = (v, d) => typeof v === 'number' && Number.isFinite(v) ? v : d;
    const par = (v, d) => Array.isArray(v) && v.length === 2 && v.every(x => typeof x === 'number' && Number.isFinite(x)) ? v : d;
    const grupo = new Adw.PreferencesGroup({
        title: typeof cabecera.nombre === 'string' && cabecera.nombre ? cabecera.nombre : nombreArchivo,
        description: nombreArchivo,
    });

    const filaColor = (anadir, titulo, hex, alCambiar) => {
        const fila = new Adw.ActionRow({title: titulo});
        const boton = new Gtk.ColorDialogButton({
            dialog: new Gtk.ColorDialog({with_alpha: false, title: titulo}),
            rgba: hexARgba(hex), valign: Gtk.Align.CENTER,
        });
        boton.connect('notify::rgba', () => alCambiar(rgbaAHex(boton.rgba)));
        fila.add_suffix(boton);
        fila.activatable_widget = boton;
        anadir(fila);
        return fila;
    };

    // `tope` = [mín, máx] del motor: el rango se ensancha hasta ahí para no recortar valores del archivo.
    const spin = (anadir, titulo, subtitulo, min, max, paso, valor, digitos, alCambiar, tope = null) => {
        if (tope) {
            min = Math.max(tope[0], Math.min(min, valor));
            max = Math.min(tope[1], Math.max(max, valor));
        }
        const fila = new Adw.SpinRow({
            title: titulo, subtitle: subtitulo ?? '', digits: digitos === 0 ? 0 : 4,
            adjustment: new Gtk.Adjustment({lower: min, upper: max, step_increment: paso, page_increment: paso * 5}),
        });
        fila.value = Math.min(max, Math.max(min, valor));
        let ultimo = fila.value;
        fila.connect('notify::value', () => {
            if (Math.abs(fila.value - ultimo) < 1e-9) return;
            ultimo = fila.value;
            alCambiar(fila.value);
        });
        anadir(fila);
        return fila;
    };

    // Par [mín, máx] como dos filas; si se cruzan, se ajusta la otra.
    const spinPar = (anadir, capa, tipo, clave, titMin, titMax, min, max, paso, digitos, valor, tope) => {
        const redondeo = v => Math.round(v * 1e4) / 1e4;
        const guardarPar = () => guarda.programar(ruta, capa, clave, [redondeo(a.value), redondeo(b.value)], tipo);
        const a = spin(anadir, titMin, null, min, max, paso, valor[0], digitos, () => {
            if (a.value > b.value) b.value = a.value;
            guardarPar();
        }, tope);
        const b = spin(anadir, titMax, null, min, max, paso, valor[1], digitos, () => {
            if (b.value < a.value) a.value = b.value;
            guardarPar();
        }, tope);
    };

    if (typeof cabecera.fondo === 'string' || cabecera.fondo === undefined)
        filaColor(f => grupo.add(f), 'Color de fondo', cabecera.fondo ?? '#000000',
            hex => guarda.programar(ruta, null, 'fondo', hex));
    else
        grupo.add(new Adw.ActionRow({title: 'Fondo', subtitle: 'Degradado: edítalo en el archivo'}));

    capas.forEach((capa, i) => {
        const v = capa.valores;
        const tipo = capa.tipo;
        const exp = new Adw.ExpanderRow({title: TIPOS[tipo] ?? (tipo || 'Capa')});
        const anadir = f => exp.add_row(f);
        const fijarValor = (clave, valor) => guarda.programar(ruta, i, clave, valor, tipo);
        const entero = (clave, titulo, subtitulo, min, max, def) =>
            spin(anadir, titulo, subtitulo, min, max, 1, num(v[clave], def), 0, x => fijarValor(clave, Math.round(x)));
        const real = (clave, titulo, min, max, paso, digitos, def, tope = null) =>
            spin(anadir, titulo, null, min, max, paso, num(v[clave], def), digitos,
                x => fijarValor(clave, Math.round(x * 1e4) / 1e4), tope);
        const color = (clave, titulo, def) =>
            filaColor(anadir, titulo, typeof v[clave] === 'string' ? v[clave] : def, hex => fijarValor(clave, hex));
        const pares = (clave, tMin, tMax, min, max, paso, digitos, def, tope = null) =>
            spinPar(anadir, i, tipo, clave, tMin, tMax, min, max, paso, digitos, par(v[clave], def), tope);

        if (tipo !== 'svg')
            entero('fps', 'Fluidez (FPS)', 'Limitado por el FPS máximo global', 1, 60, FPS_DEFECTO[tipo] ?? 4);

        if (tipo === 'estrellas') {
            entero('cantidad', 'Cantidad', null, 0, 5000, 400);
            color('color', 'Color', '#ffffff');
            pares('brillo', 'Brillo mínimo', 'Brillo máximo', 0, 1, 0.01, 2, [0.25, 1.0]);
            real('titilan', 'Proporción que titila', 0, 1, 0.01, 2, 0.15);
            pares('periodo_titileo', 'Titileo más rápido (s)', 'Titileo más lento (s)', 0.1, 60, 0.1, 1, [2, 6], [0.1, 3600]);
            pares('tamano', 'Tamaño mínimo', 'Tamaño máximo', 0.05, 64, 0.05, 2, [0.6, 1.8]);
        } else if (tipo === 'onda') {
            real('velocidad', 'Velocidad (ciclos/s)', -5, 5, 0.005, 3, 0.03, [-100, 100]);
            real('amplitud', 'Amplitud', 0, 0.5, 0.005, 3, 0.02);
            real('y', 'Altura', 0, 1, 0.01, 2, 0.83, [-1, 2]);
            real('brillo_halo', 'Brillo del halo', 0, 1, 0.01, 2, 0.35);
            const COLORES_LINEA = ['#22d3ee', '#a855f7'];
            const lineas = Array.isArray(v.lineas)
                ? v.lineas.filter(l => l && typeof l === 'object' && !Array.isArray(l)).map((l, k) => ({
                    ...l,
                    color: typeof l.color === 'string' ? l.color : (COLORES_LINEA[k] ?? '#ffffff'),
                    grosor: num(l.grosor, 1.5),
                })) : [];
            lineas.forEach((l, k) => {
                const guardarLineas = () => fijarValor('lineas', lineas.map(x => ({...x})));
                filaColor(anadir, `Línea ${k + 1}: color`, l.color, hex => { l.color = hex; guardarLineas(); });
                spin(anadir, `Línea ${k + 1}: grosor`, null, 0.1, 20, 0.1, l.grosor, 1,
                    x => { l.grosor = Math.round(x * 1e4) / 1e4; guardarLineas(); });
            });
        } else if (tipo === 'polvo') {
            entero('cantidad', 'Cantidad', null, 0, 5000, 150);
            color('color', 'Color', '#ffffff');
            pares('brillo', 'Brillo mínimo', 'Brillo máximo', 0, 1, 0.01, 2, [0.2, 0.8]);
            pares('deriva', 'Velocidad mínima', 'Velocidad máxima', 0, 1, 0.001, 3, [0.002, 0.008], [0, 10]);
            real('direccion', 'Dirección (grados)', -360, 360, 1, 0, 200, [-3600, 3600]);
            pares('vaiven', 'Vaivén mínimo (px)', 'Vaivén máximo (px)', 0, 200, 0.5, 1, [2, 6]);
            pares('periodo_vaiven', 'Periodo mínimo (s)', 'Periodo máximo (s)', 0.5, 600, 0.5, 1, [6, 14]);
            pares('tamano', 'Tamaño mínimo', 'Tamaño máximo', 0.05, 64, 0.05, 2, [0.5, 1.5]);
        } else if (tipo === 'ascii') {
            entero('escala', 'Tamaño del carácter', 'Múltiplo de 8 px', 1, 8, 2);
            color('color', 'Color', '#ffffff');
            pares('brillo', 'Brillo mínimo', 'Brillo máximo', 0, 1, 0.01, 2, [0.15, 0.9]);
            filasModo(exp, v, fijarValor, spin);
        } else if (tipo === 'svg') {
            real('x', 'Posición X', -1, 2, 0.01, 2, 0.8);
            real('y', 'Posición Y', -1, 2, 0.01, 2, 0.15);
            real('ancho', 'Ancho', 0.001, 1, 0.001, 3, 0.08);
        }
        grupo.add(exp);
    });
    return grupo;
}

function construirPaginaEscenas(window) {
    const pagina = new Adw.PreferencesPage({title: 'Escenas', icon_name: 'applications-graphics-symbolic'});
    const guarda = new GuardaEscenas(window);
    window.connect('close-request', () => { guarda.volcarTodo(); return false; });

    const carpeta = carpetaEscenas();
    const archivos = listarEscenas(carpeta);
    if (archivos.length === 0) {
        const g = new Adw.PreferencesGroup();
        g.add(new Adw.ActionRow({title: 'No hay escenas', subtitle: `No se encontraron archivos .toml en ${carpeta}`}));
        pagina.add(g);
        return pagina;
    }
    for (const nombre of archivos) {
        const ruta = GLib.build_filenamev([carpeta, nombre]);
        try {
            pagina.add(construirGrupoEscena(guarda, ruta, nombre, leerEscena(ruta)));
        } catch (e) {
            console.warn(`Lumen: no se pudo leer la escena ${nombre}: ${e.message}`);
            const g = new Adw.PreferencesGroup({title: nombre});
            g.add(new Adw.ActionRow({title: 'No se pudo leer la escena', subtitle: e.message}));
            pagina.add(g);
        }
    }
    return pagina;
}

export default class LumenPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const cfg = leerConfig();
        const num = (v, d) => typeof v === 'number' && Number.isFinite(v) ? v : d;
        const bool = (v, d) => typeof v === 'boolean' ? v : d;

        const pagina = new Adw.PreferencesPage({title: 'Lumen', icon_name: 'preferences-desktop-wallpaper-symbolic'});
        const grupo = new Adw.PreferencesGroup({title: 'Fondo animado'});
        pagina.add(grupo);

        // Carpeta de escenas.
        const filaCarpeta = new Adw.ActionRow({title: 'Carpeta de escenas'});
        const etiqueta = new Gtk.Label({
            label: typeof cfg.carpeta === 'string' && cfg.carpeta ? cfg.carpeta : '(por defecto)',
            ellipsize: 3, valign: Gtk.Align.CENTER, css_classes: ['dim-label'],
        });
        const botonCarpeta = new Gtk.Button({label: 'Elegir…', valign: Gtk.Align.CENTER});
        filaCarpeta.add_suffix(etiqueta);
        filaCarpeta.add_suffix(botonCarpeta);
        botonCarpeta.connect('clicked', () => {
            const dialogo = new Gtk.FileDialog({title: 'Carpeta de escenas'});
            const actual = typeof cfg.carpeta === 'string' && cfg.carpeta ? expandir(cfg.carpeta) : null;
            if (actual) dialogo.set_initial_folder(Gio.File.new_for_path(actual));
            dialogo.select_folder(window, null, (d, res) => {
                try {
                    const f = d.select_folder_finish(res);
                    const ruta = f?.get_path();
                    if (!ruta) return;
                    cfg.carpeta = ruta;
                    etiqueta.label = ruta;
                    guardar({carpeta: ruta});
                } catch (e) {
                    if (!e.matches?.(Gtk.DialogError, Gtk.DialogError.DISMISSED) &&
                        !e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                        window.add_toast(new Adw.Toast({title: `No se pudo elegir la carpeta: ${e.message}`}));
                }
            });
        });
        grupo.add(filaCarpeta);

        const spin = (titulo, subtitulo, min, max, paso, valor, digitos, alCambiar) => {
            const fila = new Adw.SpinRow({
                title: titulo, subtitle: subtitulo ?? '', digits: digitos,
                adjustment: new Gtk.Adjustment({lower: min, upper: max, step_increment: paso, page_increment: paso * 5}),
            });
            fila.value = Math.min(max, Math.max(min, valor));
            fila.connect('notify::value', () => alCambiar(fila.value));
            grupo.add(fila);
        };

        spin('FPS máximo', null, 1, 60, 1, num(cfg.fps_max, 10), 0,
            v => guardar({fps_max: Math.round(v)}));
        spin('Rotar cada (minutos)', '0 = nunca', 0, 1440, 1, num(cfg.rotar_cada, 10), 0,
            v => guardar({rotar_cada: Math.round(v)}));

        const orden = new Adw.ComboRow({
            title: 'Orden',
            model: Gtk.StringList.new(['Alfabético', 'Aleatorio']),
            selected: Math.max(0, ORDENES.indexOf(cfg.orden)),
        });
        orden.connect('notify::selected', () => guardar({orden: ORDENES[orden.selected] ?? ORDENES[0]}));
        grupo.add(orden);

        const interruptor = (titulo, clave, defecto, subtitulo = '') => {
            const fila = new Adw.SwitchRow({title: titulo, subtitle: subtitulo, active: bool(cfg[clave], defecto)});
            fila.connect('notify::active', () => guardar({[clave]: fila.active}));
            grupo.add(fila);
        };
        interruptor('Pausar con ventana con foco', 'pausar_con_foco', false);
        interruptor('Pausar con ventana maximizada o en pantalla completa', 'pausar_maximizada', true);
        interruptor('Pausar en modo ahorro de energía', 'pausar_ahorro', true);
        interruptor('Pintar solo lo que se ve del fondo', 'solo_visible', false,
            'Ahorra CPU: no dibuja lo que tapan las ventanas. Experimental: no usar con ventanas translúcidas');

        spin('Escala de render', '1.0 = resolución nativa', 0.25, 1.0, 0.05, num(cfg.escala, 1.0), 2,
            v => guardar({escala: flotante(Math.round(v * 100) / 100)}));

        const grupoAcc = new Adw.PreferencesGroup();
        const filaSig = new Adw.ActionRow({title: 'Siguiente escena'});
        const botonSig = new Gtk.Button({label: 'Siguiente', valign: Gtk.Align.CENTER});
        botonSig.connect('clicked', () => enviarSiguiente(ok => {
            if (!ok) window.add_toast(new Adw.Toast({title: 'Lumen no está en marcha'}));
        }));
        filaSig.add_suffix(botonSig);
        filaSig.activatable_widget = botonSig;
        grupoAcc.add(filaSig);
        pagina.add(grupoAcc);

        window.add(pagina);
        window.add(construirPaginaEscenas(window));
    }
}
