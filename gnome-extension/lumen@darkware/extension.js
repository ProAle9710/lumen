// Lumen: lanza el motor, muestra su ventana (`lumen-renderer`) como fondo mediante
// Clutter.Clone, la oculta del resto del shell y lo pausa según foco/maximizadas.
// Mecanismo tomado de hanabi-extension@jeffshee.github.io (ver spec §7.6).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Background from 'resource:///org/gnome/shell/ui/background.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {leer} from './toml.js';

const TITULO = 'lumen-renderer';
const HANABI = 'hanabi-extension@jeffshee.github.io';
const EXTENSION_ACTIVA = 1; // ExtensionState.ACTIVE
const MAX_FALLOS = 5;
const VIDA_MINIMA_S = 60; // una ejecución >= 60 s es "sana" y reinicia el contador
const ESPERA_MAX_S = 60;
const KILL_TRAS_MS = 3000;
const REINTENTO_SOCKET_MS = 500;
const MAX_REINTENTOS_SOCKET = 20;
const ENVIO_TIMEOUT_MS = 2000;

// Proceso del motor anterior (de una instancia ya desactivada) que aún no ha terminado.
// Evita que un disable->enable rápido deje dos motores solapados sobre lumen.sock.
let procViejo = null;
let esperaViejo = [];

const esRenderer = w => w?.title === TITULO;

function expandir(ruta) {
    if (ruta === '~') return GLib.get_home_dir();
    if (ruta.startsWith('~/')) return GLib.build_filenamev([GLib.get_home_dir(), ruta.slice(2)]);
    return ruta;
}

// $XDG_CONFIG_HOME/lumen/config.toml, o ~/.config/lumen/config.toml (GLib aplica ese respaldo;
// el motor hace lo mismo en ventana.rs).
function rutaConfig() {
    return GLib.build_filenamev([GLib.get_user_config_dir(), 'lumen', 'config.toml']);
}

// Tamaño físico (px de superficie) del monitor principal: geometría lógica × escala.
function tamanoPrincipal() {
    const i = Main.layoutManager.primaryIndex;
    const g = global.display.get_monitor_geometry(i);
    const e = global.display.get_monitor_scale(i) || 1;
    return `${Math.round(g.width * e)}x${Math.round(g.height * e)}`;
}

function leerConfig() {
    let c = {};
    try {
        c = leer(rutaConfig());
    } catch (e) {
        console.warn(`Lumen: no se pudo leer config.toml, uso valores por defecto: ${e.message}`);
    }
    const bool = (v, d) => typeof v === 'boolean' ? v : d;
    return {
        binario: expandir(typeof c.binario === 'string' && c.binario ? c.binario : '~/.local/bin/lumen'),
        pausarConFoco: bool(c.pausar_con_foco, false),
        pausarMaximizada: bool(c.pausar_maximizada, true),
    };
}

// ---------------------------------------------------------------------------
// Motor: proceso hijo con reinicio con espera creciente + envío de órdenes.
// ---------------------------------------------------------------------------
class Motor {
    constructor(binario, tamano) {
        this._binario = binario;
        this._tamano = tamano;       // 'WxH' físico del monitor principal
        this._proc = null;
        this._parado = false;
        this._fallos = 0;
        this._reintentoId = 0;
        this._killId = 0;
        this._gen = 0;               // generación del proceso (descarta resultados viejos)
        this._deseado = null;        // true = pausa
        this._enviado = null;        // último estado confirmado al motor actual
        this._enviando = false;
        this._socketRetryId = 0;
        this._cancel = null;         // Cancellable del envío en curso
        this._timeoutId = 0;         // timeout de 2 s del envío en curso
        this._espera = null;         // callback registrado esperando al motor viejo
    }

    iniciar() {
        this._parado = false;
        if (procViejo) {
            // El motor anterior sigue vivo (SIGTERM enviado, force_exit a los 3 s): esperar.
            this._espera = () => { this._espera = null; this._lanzar(); };
            esperaViejo.push(this._espera);
            return;
        }
        this._lanzar();
    }

    /** Cambia de binario: para el motor actual y arranca el nuevo cuando el viejo haya salido. */
    reiniciar(binario) {
        this.detener();
        this._binario = binario;
        this._fallos = 0;
        this.iniciar();
    }

    _lanzar() {
        this._reintentoId = 0;
        if (this._parado) return;
        const t0 = GLib.get_monotonic_time();
        let proc;
        try {
            proc = Gio.Subprocess.new([this._binario, '--monitor', this._tamano], Gio.SubprocessFlags.NONE);
        } catch (e) {
            console.error(`Lumen: no se pudo lanzar ${this._binario}: ${e.message}`);
            this._tras_salida(0);
            return;
        }
        this._proc = proc;
        this._gen++;
        this._enviado = null;
        if (this._socketRetryId) { GLib.source_remove(this._socketRetryId); this._socketRetryId = 0; }
        proc.wait_async(null, (p, res) => {
            try { p.wait_finish(res); } catch (_e) { /* ignorar */ }
            if (this._proc === p) this._proc = null;
            if (this._killId) { GLib.source_remove(this._killId); this._killId = 0; }
            if (procViejo === p) {
                procViejo = null;
                const esperas = esperaViejo;
                esperaViejo = [];
                esperas.forEach(f => f());
            }
            if (this._parado) return;
            this._tras_salida((GLib.get_monotonic_time() - t0) / 1e6);
        });
        // Reenviar el estado actual al motor recién arrancado.
        this._intentarEnviar(0);
    }

    _tras_salida(duracionS) {
        if (duracionS >= VIDA_MINIMA_S) this._fallos = 0;
        this._fallos++;
        if (this._fallos >= MAX_FALLOS) {
            console.error(`Lumen: el motor falló ${MAX_FALLOS} veces seguidas en menos de ${VIDA_MINIMA_S} s; dejo de reintentar (se ve el fondo normal de GNOME)`);
            return;
        }
        const espera = Math.min(ESPERA_MAX_S, 2 ** (this._fallos - 1));
        console.warn(`Lumen: el motor terminó tras ${duracionS.toFixed(1)} s; reintento en ${espera} s (fallo ${this._fallos}/${MAX_FALLOS})`);
        this._reintentoId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, espera, () => {
            this._lanzar();
            return GLib.SOURCE_REMOVE;
        });
    }

    /** Informa al motor del tamaño físico del monitor principal (`tamano WxH`). */
    fijarTamano(tamano) {
        if (tamano === this._tamano) return;
        this._tamano = tamano; // un relanzamiento ya usa el valor nuevo con --monitor
        if (this._proc) this._orden(`tamano ${tamano}`, ok => {
            if (!ok) console.warn('Lumen: no se pudo enviar el tamaño del monitor');
        });
    }

    /** Fija el estado deseado; solo se envía si cambia. */
    fijarPausa(pausa) {
        this._deseado = pausa;
        if (this._enviado === pausa) return;
        this._intentarEnviar(0);
    }

    _intentarEnviar(n) {
        if (this._enviando || !this._proc || this._deseado === null) return;
        const pausa = this._deseado;
        if (this._enviado === pausa) return;
        const gen = this._gen;
        this._enviando = true;
        this._orden(pausa ? 'pausa' : 'sigue', ok => {
            this._enviando = false;
            if (this._parado) return;
            if (gen !== this._gen) {
                this._intentarEnviar(0); // el motor se reinició: reenviar el estado actual
                return;
            }
            if (ok) {
                this._enviado = pausa;
                this._intentarEnviar(0); // por si cambió mientras tanto
            } else {
                if (n === MAX_REINTENTOS_SOCKET)
                    console.warn('Lumen: el socket de control no responde; sigo reintentando mientras el motor viva');
                // Espera creciente 0,5 s .. 8 s mientras el proceso siga vivo.
                const espera = Math.min(8000, REINTENTO_SOCKET_MS * 2 ** Math.min(n, 4));
                this._socketRetryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, espera, () => {
                    this._socketRetryId = 0;
                    this._intentarEnviar(Math.min(n + 1, MAX_REINTENTOS_SOCKET + 1));
                    return GLib.SOURCE_REMOVE;
                });
            }
        });
    }

    _orden(texto, cb) {
        const ruta = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'lumen.sock']);
        const cliente = new Gio.SocketClient();
        const cancel = new Gio.Cancellable();
        this._cancel = cancel;
        let hecho = false;
        let conn = null;
        const fin = ok => {
            if (hecho) return;
            hecho = true;
            if (this._timeoutId) { GLib.source_remove(this._timeoutId); this._timeoutId = 0; }
            if (this._cancel === cancel) this._cancel = null;
            if (conn) { try { conn.close(null); } catch (_e) { /* ya cerrada */ } }
            cb(ok);
        };
        // Si el motor no contesta en 2 s se cancela y se reintenta según la política normal.
        this._timeoutId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ENVIO_TIMEOUT_MS, () => {
            this._timeoutId = 0;
            cancel.cancel();
            fin(false);
            return GLib.SOURCE_REMOVE;
        });
        cliente.connect_async(new Gio.UnixSocketAddress({path: ruta}), cancel, (c, res) => {
            try {
                conn = c.connect_finish(res);
            } catch (_e) {
                fin(false);
                return;
            }
            if (hecho) { try { conn.close(null); } catch (_e) { /* nada */ } return; }
            conn.get_output_stream().write_all_async(new TextEncoder().encode(`${texto}\n`),
                GLib.PRIORITY_DEFAULT, cancel, (o, r2) => {
                    try {
                        o.write_all_finish(r2);
                    } catch (_e) {
                        fin(false);
                        return;
                    }
                    const inp = new Gio.DataInputStream({base_stream: conn.get_input_stream()});
                    inp.read_line_async(GLib.PRIORITY_DEFAULT, cancel, (i, r3) => {
                        try {
                            i.read_line_finish_utf8(r3);
                            fin(true);
                        } catch (_e) {
                            fin(false);
                        }
                    });
                });
        });
    }

    /** SIGTERM y espera (force_exit a los 3 s). No bloquea el shell. */
    detener() {
        this._parado = true;
        if (this._reintentoId) { GLib.source_remove(this._reintentoId); this._reintentoId = 0; }
        if (this._socketRetryId) { GLib.source_remove(this._socketRetryId); this._socketRetryId = 0; }
        if (this._timeoutId) { GLib.source_remove(this._timeoutId); this._timeoutId = 0; }
        this._cancel?.cancel();
        if (this._espera) {
            esperaViejo = esperaViejo.filter(f => f !== this._espera);
            this._espera = null;
        }
        const proc = this._proc;
        if (!proc) return;
        procViejo = proc;
        try { proc.send_signal(15); } catch (_e) { /* ya muerto */ }
        // El callback de wait_async (en _lanzar) quita este timeout al terminar el proceso.
        this._killId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, KILL_TRAS_MS, () => {
            this._killId = 0;
            try { proc.force_exit(); } catch (_e) { /* ya muerto */ }
            return GLib.SOURCE_REMOVE;
        });
    }
}

// ---------------------------------------------------------------------------
// Capa de fondo de un monitor: Clutter.Clone de la ventana del motor.
// ---------------------------------------------------------------------------
class CapaMonitor {
    constructor(backgroundActor, ventanaActores) {
        this._bg = backgroundActor;
        this._ventanaActores = ventanaActores;
        this._clone = null;
        this._source = null;
        this._sourceDestroyId = 0;

        const mon = Main.layoutManager.monitors[backgroundActor.monitor];
        backgroundActor.layout_manager = new Clutter.BinLayout();
        this._raiz = new Clutter.Actor({
            layout_manager: new Clutter.BinLayout(),
            x_expand: true,
            y_expand: true,
            width: mon ? mon.width : backgroundActor.width,
            height: mon ? mon.height : backgroundActor.height,
        });
        this._raiz.connect('destroy', () => { this._soltar(); this._raiz = null; });
        backgroundActor.add_child(this._raiz);
        this.intentar();
    }

    /** Crea el clon si ya existe la ventana del motor. */
    intentar() {
        if (this._clone || !this._raiz) return;
        const actor = this._ventanaActores().find(a => esRenderer(a.meta_window));
        if (!actor) return;
        // FILL: el clon se estira al tamaño del monitor aunque la ventana sea menor (escala < 1).
        this._clone = new Clutter.Clone({
            source: actor,
            x_expand: true,
            y_expand: true,
            x_align: Clutter.ActorAlign.FILL,
            y_align: Clutter.ActorAlign.FILL,
        });
        this._source = actor;
        this._sourceDestroyId = actor.connect('destroy', () => this._soltar());
        this._raiz.add_child(this._clone);
    }

    _soltar() {
        if (this._source && this._sourceDestroyId)
            this._source.disconnect(this._sourceDestroyId);
        this._source = null;
        this._sourceDestroyId = 0;
        if (this._clone) {
            this._clone.set_source(null);
            this._clone.destroy();
            this._clone = null;
        }
    }

    destruir() {
        this._soltar();
        const raiz = this._raiz;
        this._raiz = null;
        raiz?.destroy();
    }
}

// ---------------------------------------------------------------------------
// Lógica de pausa.
// ---------------------------------------------------------------------------
function cubreMonitor(w) {
    try {
        const r = w.get_frame_rect();
        const g = global.display.get_monitor_geometry(w.get_monitor());
        return r.x <= g.x && r.y <= g.y && r.x + r.width >= g.x + g.width && r.y + r.height >= g.y + g.height;
    } catch (_e) {
        return false;
    }
}

const TIPOS_NORMALES = [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG];

class Pausa {
    constructor(config, motor) {
        this._config = config;
        this._motor = motor;
        this._senales = [];
        this._foco = null;
        this._focoId = 0;
        this._idleId = 0;
        this._ultimo = null;
        this._conectar(global.display, 'notify::focus-window', () => { this._seguirFoco(); this._programar(); });
        this._seguirFoco();
        this._conectar(global.display, 'in-fullscreen-changed');
        this._conectar(global.display, 'window-entered-monitor');
        this._conectar(global.display, 'window-left-monitor');
        this._conectar(global.window_manager, 'map');
        this._conectar(global.window_manager, 'destroy');
        this._conectar(global.window_manager, 'minimize');
        this._conectar(global.window_manager, 'unminimize');
        this._conectar(global.window_manager, 'size-changed');
        this._conectar(global.window_manager, 'switch-workspace');
        this._conectar(global.workspace_manager, 'active-workspace-changed');
        this._conectar(Main.layoutManager, 'monitors-changed');
        this._conectar(Main.overview, 'showing');
        this._conectar(Main.overview, 'hidden');
        this._conectar(Main.sessionMode, 'updated');
        this._programar();
    }

    _seguirFoco() {
        if (this._foco && this._focoId) this._foco.disconnect(this._focoId);
        this._foco = global.display.focus_window;
        this._focoId = this._foco ? this._foco.connect('notify::appears-focused', () => this._programar()) : 0;
    }

    _conectar(obj, senal, cb = () => this._programar()) {
        try {
            this._senales.push([obj, obj.connect(senal, cb)]);
        } catch (e) {
            console.warn(`Lumen: no se pudo conectar ${senal}: ${e.message}`);
        }
    }

    _programar() {
        if (this._idleId) return;
        this._idleId = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._idleId = 0;
            this._recalcular();
            return GLib.SOURCE_REMOVE;
        });
    }

    _debePausar() {
        // Pantalla bloqueada: el fondo no se ve.
        if (Main.sessionMode.currentMode === 'unlock-dialog') return true;
        // Vista general y cajón de apps: el fondo se ve, nunca se pausa.
        if (Main.overview.visible) return false;
        if (this._config.pausarConFoco) {
            const f = global.display.focus_window;
            if (f && !esRenderer(f) && f.appears_focused && !f.minimized && !f.skip_taskbar &&
                TIPOS_NORMALES.includes(f.get_window_type()))
                return true;
        }
        if (this._config.pausarMaximizada) {
            const primario = Main.layoutManager.primaryIndex;
            const ws = global.workspace_manager.get_active_workspace();
            for (const w of ws.list_windows()) {
                if (esRenderer(w) || w.minimized || w.skip_taskbar || w.get_monitor() !== primario ||
                    !TIPOS_NORMALES.includes(w.get_window_type()) || !w.showing_on_its_workspace())
                    continue;
                if (w.is_maximized() || w.fullscreen || cubreMonitor(w)) return true;
            }
        }
        return false;
    }

    _recalcular() {
        const p = this._debePausar();
        if (p === this._ultimo) return;
        this._ultimo = p;
        this._motor.fijarPausa(p);
    }

    recalcular() {
        this._programar();
    }

    destruir() {
        if (this._idleId) { GLib.source_remove(this._idleId); this._idleId = 0; }
        for (const [obj, id] of this._senales) {
            try { obj.disconnect(id); } catch (_e) { /* ya desconectada */ }
        }
        this._senales = [];
        if (this._foco && this._focoId) {
            try { this._foco.disconnect(this._focoId); } catch (_e) { /* ventana destruida */ }
        }
        this._foco = null;
        this._focoId = 0;
    }
}

// ---------------------------------------------------------------------------
// Extensión.
// ---------------------------------------------------------------------------
export default class LumenExtension extends Extension {
    enable() {
        this._activa = false;
        const hanabi = this._estadoHanabi();
        if (hanabi) {
            console.warn(`Lumen: Hanabi está ${hanabi}; desactívalo para usar Lumen`);
            return;
        }
        this._activa = true;
        try {
            this._habilitar();
        } catch (e) {
            console.error(`Lumen: error al activar: ${e.message}\n${e.stack}`);
            this.disable();
        }
    }

    _habilitar() {
        this._config = leerConfig();
        this._inyecciones = new InjectionManager();
        this._capas = new Set();
        this._ventanas = new Map(); // Meta.Window -> ids de señales
        this._wmSenales = [];
        this._startupId = 0;

        this._todosActores = () => global.get_window_actors();

        this._instalarOverrides();
        this._vigilarConfig();
        this._wmSenales.push([global.window_manager,
            global.window_manager.connect_after('map', (_wm, actor) => this._alMapear(actor))]);
        for (const a of this._todosActores()) this._gestionar(a.meta_window);

        this._motor = new Motor(this._config.binario, tamanoPrincipal());
        this._pausa = new Pausa(this._config, this._motor);
        this._monitoresId = Main.layoutManager.connect('monitors-changed', () => {
            this._motor?.fijarTamano(tamanoPrincipal()); // el clon sigue en FILL
        });

        if (Main.layoutManager._startingUp) {
            this._startupId = Main.layoutManager.connect('startup-complete', () => {
                Main.layoutManager.disconnect(this._startupId);
                this._startupId = 0;
                // Los fondos pueden haberse creado antes de instalar el override: rehacerlos.
                this._recargarFondos();
                this._motor.iniciar();
            });
        } else {
            this._recargarFondos();
            this._motor.iniciar();
        }
    }

    disable() {
        if (!this._activa) return;
        this._activa = false;
        const paso = (nombre, f) => {
            try { f(); } catch (e) { console.warn(`Lumen: error en disable (${nombre}): ${e.message}`); }
        };
        try {
            paso('startup', () => {
                if (this._startupId) Main.layoutManager.disconnect(this._startupId);
                this._startupId = 0;
            });
            paso('monitores', () => {
                if (this._monitoresId) Main.layoutManager.disconnect(this._monitoresId);
                this._monitoresId = 0;
            });
            paso('config', () => this._dejarDeVigilarConfig());
            paso('pausa', () => this._pausa?.destruir());
            this._pausa = null;
            paso('motor', () => this._motor?.detener());
            this._motor = null;
            paso('señales wm', () => {
                for (const [obj, id] of this._wmSenales ?? []) obj.disconnect(id);
            });
            this._wmSenales = [];
            paso('ventanas', () => {
                for (const w of [...(this._ventanas?.keys() ?? [])]) this._soltar(w);
            });
            this._ventanas = null;
            paso('capas', () => {
                for (const c of this._capas ?? []) paso('capa', () => c.destruir());
                this._capas?.clear();
            });
        } finally {
            paso('overrides', () => this._inyecciones?.clear());
            this._inyecciones = null;
            paso('fondos', () => this._recargarFondos()); // el fondo normal de GNOME vuelve
            this._config = null;
        }
    }

    _vigilarConfig() {
        this._cfgTimeoutId = 0;
        this._cfgMonitor = null;
        this._cfgSenalId = 0;
        try {
            this._cfgMonitor = Gio.File.new_for_path(rutaConfig()).monitor_file(Gio.FileMonitorFlags.NONE, null);
            this._cfgSenalId = this._cfgMonitor.connect('changed', () => {
                if (this._cfgTimeoutId) GLib.source_remove(this._cfgTimeoutId);
                this._cfgTimeoutId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 300, () => {
                    this._cfgTimeoutId = 0;
                    this._recargarConfig();
                    return GLib.SOURCE_REMOVE;
                });
            });
        } catch (e) {
            console.warn(`Lumen: no se pudo vigilar config.toml: ${e.message}`);
        }
    }

    _dejarDeVigilarConfig() {
        if (this._cfgTimeoutId) { GLib.source_remove(this._cfgTimeoutId); this._cfgTimeoutId = 0; }
        if (this._cfgMonitor) {
            if (this._cfgSenalId) this._cfgMonitor.disconnect(this._cfgSenalId);
            this._cfgMonitor.cancel();
        }
        this._cfgMonitor = null;
        this._cfgSenalId = 0;
    }

    _recargarConfig() {
        if (!this._activa || !this._config) return;
        const nueva = leerConfig();
        const cambioBin = nueva.binario !== this._config.binario;
        Object.assign(this._config, nueva); // Pausa comparte este objeto
        this._pausa?.recalcular();
        if (cambioBin) {
            console.log(`Lumen: binario cambiado a ${nueva.binario}; reinicio el motor`);
            this._motor?.reiniciar(nueva.binario);
        }
    }

    /** Devuelve 'activo', 'habilitado' o null. */
    _estadoHanabi() {
        try {
            const ext = Main.extensionManager.lookup(HANABI);
            if (!ext) return null; // no instalada
            if (ext.state === EXTENSION_ACTIVA) return 'activo';
            if (global.settings.get_strv('enabled-extensions').includes(HANABI)) return 'habilitado';
        } catch (_e) { /* ignorar */ }
        return null;
    }

    _recargarFondos() {
        global.compositor.get_laters().add(Meta.LaterType.BEFORE_REDRAW, () => {
            Main.layoutManager._updateBackgrounds();
            return GLib.SOURCE_REMOVE;
        });
    }

    // Una capa por monitor; hoy solo el principal. Para más monitores basta cambiar este predicado.
    _monitorActivo(indice) {
        return indice === Main.layoutManager.primaryIndex;
    }

    // --- ventana del motor ---
    // Se mantiene minimizada para que no tape el escritorio. Un Clutter.Clone de su actor
    // sigue pintando aunque la ventana esté minimizada (comprobado en vivo; mismo mecanismo
    // que Hanabi), así que el clon necesita la ventana existente pero no visible.
    _alMapear(actor) {
        const w = actor.meta_window;
        if (w) this._gestionar(w);
        if (esRenderer(w)) for (const c of this._capas) c.intentar();
    }

    _gestionar(w) {
        if (!esRenderer(w) || this._ventanas.has(w)) return;
        const ids = [
            w.connect('notify::minimized', () => { if (!w.minimized) w.minimize(); }),
            w.connect_after('shown', () => { if (!w.minimized) w.minimize(); }),
            w.connect('unmanaged', () => this._soltar(w)),
        ];
        this._ventanas.set(w, ids);
        w.minimize();
    }

    _soltar(w) {
        const ids = this._ventanas?.get(w);
        if (!ids) return;
        for (const id of ids) w.disconnect(id);
        this._ventanas.delete(w);
    }

    // --- ocultar la ventana en Alt-Tab, overview, dock y lista de ventanas ---
    _instalarOverrides() {
        const inj = this._inyecciones;
        const self = this;

        inj.overrideMethod(Background.BackgroundManager.prototype, '_createBackgroundActor', orig => {
            return function () {
                const actor = orig.call(this);
                const lock = this._container?.style_class?.includes('screen-shield-background') ?? false;
                if (!lock && self._monitorActivo(actor.monitor)) {
                    const capa = new CapaMonitor(actor, self._todosActores);
                    self._capas.add(capa);
                    actor.connect('destroy', () => self._capas?.delete(capa));
                }
                return actor;
            };
        });
        // La ventana del motor NO se oculta (decisión del usuario, spec §12): se ve en Alt-Tab,
        // vista general y dock. Solo se muestra además, clonada, como fondo.
    }
}
