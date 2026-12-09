// Ventana de opciones de Lumen (GNOME 51, ESM). Cada cambio escribe config.toml al instante.
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {leer, escribir, flotante} from './toml.js';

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

        const interruptor = (titulo, clave, defecto) => {
            const fila = new Adw.SwitchRow({title: titulo, active: bool(cfg[clave], defecto)});
            fila.connect('notify::active', () => guardar({[clave]: fila.active}));
            grupo.add(fila);
        };
        interruptor('Pausar con ventana con foco', 'pausar_con_foco', false);
        interruptor('Pausar con ventana maximizada o en pantalla completa', 'pausar_maximizada', true);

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
    }
}
