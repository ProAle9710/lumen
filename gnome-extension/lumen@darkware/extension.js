// Lumen: lanza el motor, muestra su ventana (`lumen-renderer`) como fondo mediante
// Clutter.Clone, la oculta del resto del shell y lo pausa según foco/maximizadas.
// Mecanismo tomado de hanabi-extension@jeffshee.github.io (ver spec §7.6).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {Extension, InjectionManager} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Background from 'resource:///org/gnome/shell/ui/background.js';
import * as Layout from 'resource:///org/gnome/shell/ui/layout.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {QuickMenuToggle, SystemIndicator} from 'resource:///org/gnome/shell/ui/quickSettings.js';
import * as Workspace from 'resource:///org/gnome/shell/ui/workspace.js';
import * as WorkspaceThumbnail from 'resource:///org/gnome/shell/ui/workspaceThumbnail.js';

import {leer} from './toml.js';
import {regionVisible} from './region.js';
import {indiceRenderer, tamanoFisico, recortarTamanos, cadenaMonitores, textoOrden,
    ordenTamanos, pausaMonitores} from './monitores.js';

const HANABI = 'hanabi-extension@jeffshee.github.io';
const EXTENSION_ACTIVA = 1; // ExtensionState.ACTIVE
const MAX_FALLOS = 5;
const VIDA_MINIMA_S = 60; // una ejecución >= 60 s es "sana" y reinicia el contador
const ESPERA_MAX_S = 60;
const KILL_TRAS_MS = 3000;
const REINTENTO_SOCKET_MS = 500;
const MAX_REINTENTOS_SOCKET = 20;
const REINTENTO_RECHAZO_MS = 500;  // espera propia de una clave cuyo `error` es del motor (lienzo aún sin crear)
const MAX_RECHAZOS = 10;           // tras tantos `error` seguidos se deja la clave hasta que cambie su texto
const ENVIO_TIMEOUT_MS = 2000;
const VISIBLE_MS = 50;        // separación mínima entre cálculos de la región visible
const ANIMACION_MS = 300;     // margen para que acaben las animaciones del shell
const MAX_REVISIONES = 15;      // reintentos (1 s) de enganchar los clones a las ventanas del motor
const MARGEN_VISIBLE = 16;    // px lógicos que se encogen las ventanas al restarlas

// Proceso del motor anterior (de una instancia ya desactivada) que aún no ha terminado.
// Evita que un disable->enable rápido deje dos motores solapados sobre lumen.sock.
let procViejo = null;
let esperaViejo = [];
// Pausa manual del usuario (botón del menú rápido). Vive en el módulo para sobrevivir a
// disable()/enable() (p. ej. al bloquear la pantalla); se pierde al reiniciar el shell.
let pausadoManual = false;

// Ventana de cualquier lienzo del motor: `lumen-renderer` (monitor 0) o `lumen-renderer-<i>`.
const esRenderer = w => indiceRenderer(w?.title) >= 0;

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

// Tamaños físicos (px de superficie) de todos los monitores, en el orden de
// Main.layoutManager.monitors: geometría lógica × escala.
function tamanosMonitores() {
    const out = [];
    for (let i = 0; i < Main.layoutManager.monitors.length; i++)
        out.push(tamanoFisico(global.display.get_monitor_geometry(i), global.display.get_monitor_scale(i)));
    return recortarTamanos(out);
}

// ~/.local/bin/lumen si existe; si no, el del sistema (RPM).
function binarioDefecto() {
    const u = expandir('~/.local/bin/lumen');
    return GLib.file_test(u, GLib.FileTest.EXISTS) ? u : '/usr/bin/lumen';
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
        binario: expandir(typeof c.binario === 'string' && c.binario ? c.binario : binarioDefecto()),
        pausarConFoco: bool(c.pausar_con_foco, false),
        pausarMaximizada: bool(c.pausar_maximizada, true),
        pausarAhorro: bool(c.pausar_ahorro, true),
        soloVisible: bool(c.solo_visible, false),
    };
}

// ---------------------------------------------------------------------------
// Motor: proceso hijo con reinicio con espera creciente + envío de órdenes.
// ---------------------------------------------------------------------------
class Motor {
    constructor(binario, tamanos, primario = 0) {
        this._binario = binario;
        this._tamanos = recortarTamanos(tamanos); // 'WxH' físico de cada monitor (índice del shell)
        this._primario = primario;   // monitor principal del shell (solo cuenta con un motor antiguo)
        this._legado = false;        // motor sin multimonitor: solo se atiende el monitor principal
        this._tamanosMotor = [];     // tamaños que tiene el motor en marcha (se igualan con `tamano`/`monitores`)
        this._reducido = false;      // arranque de prueba con un solo monitor tras un fallo inmediato
        this._proc = null;
        this._parado = false;
        this._fallos = 0;
        this._reintentoId = 0;
        this._killId = 0;
        this._gen = 0;               // generación del proceso (descarta resultados viejos)
        this._deseado = new Map();   // clave ('g', 'p<i>', 'v<i>') -> valor deseado
        this._enviado = new Map();   // clave -> texto de la última orden confirmada al motor actual
        this._enviando = false;
        this._retryId = 0;
        this._rechazos = new Map();  // clave -> {texto, n, hasta}: el motor respondió `error` (se salta sin bloquear las demás)
        this._visDesistido = false;  // el motor no conoce `visible`
        this._visCbs = new Map();    // monitor -> callback al confirmarse su región deseada
        this._activas = new Set();   // órdenes en vuelo ({cancel, timeoutId}): cada una con el suyo
        this._espera = null;         // callback registrado esperando al motor viejo
    }

    /** Monitores (índices del shell) que tienen lienzo en el motor. */
    get lienzos() {
        return this._legado ? [this._primario] : this._tamanos.map((_t, i) => i);
    }

    /** Índice de monitor del motor para el monitor `i` del shell, o -1 si no tiene lienzo. */
    indiceMotor(i) {
        if (this._legado) return i === this._primario ? 0 : -1;
        return i >= 0 && i < this._tamanos.length ? i : -1;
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
        this._legado = false; // el binario nuevo puede ya soportar varios monitores
        this._reducido = false;
        this.iniciar();
    }

    // Tamaños que se piden al motor: todos, o solo el del monitor principal (motor antiguo).
    _efectivos() {
        if (this._legado) return [this._tamanos[this._primario] ?? this._tamanos[0]];
        return this._tamanos;
    }

    _ctx() {
        return {total: this._tamanos.length, legado: this._legado, primario: this._primario,
            visDesistido: this._visDesistido};
    }

    _lanzar() {
        this._reintentoId = 0;
        if (this._parado) return;
        const t0 = GLib.get_monotonic_time();
        let proc;
        // Tras un fallo inmediato con varios monitores se prueba con uno solo (un binario antiguo
        // no entiende la lista); la lista completa se pide luego con `monitores`.
        const efectivos = this._efectivos();
        const lanzados = this._reducido ? [efectivos[0]] : efectivos;
        try {
            proc = Gio.Subprocess.new([this._binario, '--monitor', cadenaMonitores(lanzados)], Gio.SubprocessFlags.NONE);
        } catch (e) {
            console.error(`Lumen: no se pudo lanzar ${this._binario}: ${e.message}`);
            this._tras_salida(0);
            return;
        }
        this._proc = proc;
        this._gen++;
        this._tamanosMotor = [...lanzados];
        this._enviado.clear(); // un motor nuevo arranca sin pausas y con `visible todo`
        this._rechazos.clear();
        if (this._retryId) { GLib.source_remove(this._retryId); this._retryId = 0; }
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
        this._bombear(0);
    }

    _tras_salida(duracionS) {
        // Salida inmediata con varios monitores a la primera: quizá el binario no admite la lista.
        if (!this._reducido && !this._legado && this._fallos === 0 && duracionS < 3 && this._efectivos().length > 1) {
            console.warn('Lumen: el motor salió nada más arrancar con varios monitores; pruebo con uno');
            this._reducido = true;
        }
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

    /**
     * Informa al motor de los tamaños físicos de todos los monitores (`monitores ...`; `tamano`
     * si sigue habiendo uno solo). `primario`: monitor principal del shell (solo para motores antiguos).
     */
    fijarTamanos(tamanos, primario = this._primario) {
        const nuevos = recortarTamanos(tamanos);
        if (nuevos.join(',') === this._tamanos.join(',') && primario === this._primario) return;
        this._tamanos = nuevos; // un relanzamiento ya usa el valor nuevo con --monitor
        this._primario = primario;
        this._bombear(0);
    }

    /** Pausa global (manual, ahorro, bloqueo...); solo se envía si cambia. */
    fijarPausa(pausa) {
        this._deseado.set('g', pausa);
        this._bombear(0);
    }

    /** Fija de golpe la pausa global y la de cada monitor (`mon[i]`), con un solo bombeo (sin órdenes intermedias). */
    fijarPausas(pausa, mon) {
        this._deseado.set('g', pausa);
        mon.forEach((p, i) => this._deseado.set(`p${i}`, p));
        this._bombear(0);
    }

    /** Pausa propia del monitor `i` (pantalla completa, ventanas que lo tapan...). */
    fijarPausaMonitor(i, pausa) {
        if (this._deseado.get(`p${i}`) === pausa) return;
        this._deseado.set(`p${i}`, pausa);
        this._bombear(0);
    }

    /**
     * Fija la región visible deseada del monitor `i` (`todo`, `nada` o `x,y,w,h;...`); solo se envía
     * si cambia. `alConfirmar` se llama cuando el motor ya tiene esa región (o cuando se sustituya la petición).
     */
    fijarVisible(i, texto, alConfirmar = null) {
        this._deseado.set(`v${i}`, texto);
        if (alConfirmar) this._visCbs.set(i, alConfirmar); // sin callback no se borra uno pendiente
        const orden = textoOrden(`v${i}`, this._deseado, this._ctx());
        if (orden !== null && this._enviado.get(`v${i}`) === orden) {
            this._avisarVisible(i);
            return;
        }
        this._bombear(0);
    }

    olvidarAvisoVisible() { this._visCbs.clear(); }

    _avisarVisible(i) {
        const cb = this._visCbs.get(i);
        this._visCbs.delete(i);
        cb?.();
    }

    // Orden pendiente: primero igualar tamaños, luego la primera clave cuyo texto no esté confirmado.
    _siguiente() {
        const efectivos = this._efectivos();
        if (efectivos.join(',') !== this._tamanosMotor.join(','))
            return {clave: 'T', texto: ordenTamanos(this._tamanosMotor, efectivos)};
        const ctx = this._ctx();
        // Las pausas antes que las regiones.
        const claves = [...this._deseado.keys()].sort((a, b) => (a[0] === 'v') - (b[0] === 'v'));
        const ahora = GLib.get_monotonic_time() / 1000;
        for (const clave of claves) {
            const texto = textoOrden(clave, this._deseado, ctx);
            if (texto === null || this._enviado.get(clave) === texto) continue;
            const r = this._rechazos.get(clave);
            if (r && r.texto === texto && r.hasta > ahora) continue; // el motor la rechazó: espera propia
            return {clave, texto};
        }
        return null;
    }

    // Envía de una en una las órdenes pendientes; reintenta con espera creciente si el socket falla.
    _bombear(n) {
        if (this._enviando || !this._proc || this._parado) return;
        const sig = this._siguiente();
        if (!sig) { this._agendarRechazos(); return; }
        const {clave, texto} = sig;
        if (this._retryId) { GLib.source_remove(this._retryId); this._retryId = 0; }
        const gen = this._gen;
        const efectivos = this._efectivos();
        this._enviando = true;
        this._orden(texto, (ok, desconocida, rechazada) => {
            this._enviando = false;
            if (this._parado) return;
            if (gen !== this._gen) { this._bombear(0); return; } // el motor se reinició: reenviar
            if (desconocida) {
                this._alDesconocida(clave, texto);
                this._bombear(0);
                return;
            }
            if (ok) {
                if (clave === 'T') {
                    this._tamanosMotor = [...efectivos];
                    this._rechazos.clear(); // lienzos nuevos: lo rechazado puede aceptarse ya
                    // Los lienzos redimensionados o nuevos pierden la región (y pausa propia): reenviar.
                    for (const k of [...this._enviado.keys()]) if (k[0] !== 'g') this._enviado.delete(k);
                } else {
                    this._enviado.set(clave, texto);
                    if (clave[0] === 'v' && textoOrden(clave, this._deseado, this._ctx()) === texto)
                        this._avisarVisible(Number(clave.slice(1)));
                }
                this._rechazos.delete(clave);
                this._bombear(0); // por si cambió algo mientras tanto
                return;
            }
            if (rechazada && clave !== 'T') {
                // `error` del motor (p. ej. el lienzo `i` aún no existe, o no se pudo crear): solo esta
                // clave espera; las demás siguen enviándose.
                const r = this._rechazos.get(clave);
                const veces = (r && r.texto === texto ? r.n : 0) + 1;
                const hasta = veces >= MAX_RECHAZOS ? Infinity : GLib.get_monotonic_time() / 1000 + REINTENTO_RECHAZO_MS;
                this._rechazos.set(clave, {texto, n: veces, hasta});
                if (veces === MAX_RECHAZOS)
                    console.warn(`Lumen: el motor rechaza la orden '${texto}' para la clave '${clave}'; dejo de reintentarla`);
                this._bombear(0);
                return;
            }
            if (n === MAX_REINTENTOS_SOCKET)
                console.warn('Lumen: el socket de control no responde; sigo reintentando mientras el motor viva');
            // Espera creciente 0,5 s .. 8 s mientras el proceso siga vivo.
            const espera = Math.min(8000, REINTENTO_SOCKET_MS * 2 ** Math.min(n, 4));
            this._retryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, espera, () => {
                this._retryId = 0;
                this._bombear(Math.min(n + 1, MAX_REINTENTOS_SOCKET + 1));
                return GLib.SOURCE_REMOVE;
            });
        });
    }

    // Si solo quedan claves rechazadas, reintenta la más próxima cuando venza su espera.
    _agendarRechazos() {
        if (this._retryId) return;
        const ahora = GLib.get_monotonic_time() / 1000;
        let min = Infinity;
        for (const [clave, r] of this._rechazos) {
            const texto = textoOrden(clave, this._deseado, this._ctx());
            if (texto === r.texto && this._enviado.get(clave) !== texto && r.hasta !== Infinity) min = Math.min(min, r.hasta);
        }
        if (min === Infinity) return;
        this._retryId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, Math.max(50, Math.ceil(min - ahora)), () => {
            this._retryId = 0;
            this._bombear(0);
            return GLib.SOURCE_REMOVE;
        });
    }

    // El motor respondió `orden desconocida`: es una versión antigua. Siempre cambia el estado
    // para no repetir la misma orden en bucle.
    _alDesconocida(clave, texto) {
        if (clave === 'T' || /^((pausa|sigue) \d+$|visible \d+ )/.test(texto)) {
            if (!this._legado) console.warn('Lumen: el motor no admite varios monitores (versión antigua); solo uso el monitor principal');
            this._legado = true;
            this._reducido = false;
            this.alLegado?.(); // la extensión rehace los fondos (solo el principal lleva clon)
            this._tamanosMotor = [this._tamanosMotor[0]]; // lo que lanzó (o el único lienzo que tiene)
            return;
        }
        if (clave[0] === 'v') {
            if (!this._visDesistido) console.warn('Lumen: el motor no conoce la orden "visible" (versión antigua); desisto');
            this._visDesistido = true;
            return;
        }
        this._enviado.set(clave, texto);
    }

    /** Orden puntual `siguiente`: no toca el estado de pausa ni cancela otras órdenes en vuelo. */
    siguienteEscena() {
        if (!this._proc) return;
        this._orden('siguiente', ok => {
            if (!ok) console.warn('Lumen: no se pudo enviar la orden "siguiente"');
        });
    }

    _orden(texto, cb) {
        const ruta = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'lumen.sock']);
        const cliente = new Gio.SocketClient();
        const cancel = new Gio.Cancellable();
        const activa = {cancel, timeoutId: 0};
        this._activas.add(activa);
        let hecho = false;
        let conn = null;
        const fin = (ok, desconocida = false, rechazada = false) => {
            if (hecho) return;
            hecho = true;
            if (activa.timeoutId) { GLib.source_remove(activa.timeoutId); activa.timeoutId = 0; }
            this._activas.delete(activa);
            if (conn) { try { conn.close(null); } catch (_e) { /* ya cerrada */ } }
            cb(ok, desconocida, rechazada);
        };
        // Si el motor no contesta en 2 s se cancela y se reintenta según la política normal.
        activa.timeoutId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ENVIO_TIMEOUT_MS, () => {
            activa.timeoutId = 0;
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
                            const [linea] = i.read_line_finish_utf8(r3);
                            fin(linea === 'ok', linea === 'orden desconocida', linea === 'error'); // `error`: el motor aún no puede (clave aparte); cierre sin respuesta: fallo de socket, se reintenta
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
        if (this._retryId) { GLib.source_remove(this._retryId); this._retryId = 0; }
        for (const a of [...this._activas]) {
            if (a.timeoutId) { GLib.source_remove(a.timeoutId); a.timeoutId = 0; }
            a.cancel.cancel();
        }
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
    // `indiceMotor()`: índice de lienzo del motor de este monitor (cambia si el motor pasa a modo
    // antiguo), -1 si no tiene lienzo.
    // `alDestruir(capa)`: la capa ya no existe (se destruyó ella o su fondo).
    constructor(backgroundActor, ventanaActores, indiceMotor, alDestruir) {
        this._bg = backgroundActor;
        this._ventanaActores = ventanaActores;
        this._indiceMotor = indiceMotor;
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
        this._raiz.connect('destroy', () => { this._soltar(); this._raiz = null; alDestruir(this); });
        backgroundActor.add_child(this._raiz);
        this.intentar();
    }

    esDe(backgroundActor) {
        return this._bg === backgroundActor;
    }

    /** true si le falta el clon pero este monitor tiene lienzo (la ventana del motor aún no ha aparecido). */
    pendiente() {
        return !this._clone && !!this._raiz && this._indiceMotor() >= 0;
    }

    /** Crea el clon si ya existe la ventana del motor de este monitor. */
    intentar() {
        if (this._clone || !this._raiz) return;
        const indice = this._indiceMotor();
        if (indice < 0) return;
        const actor = this._ventanaActores().find(a => indiceRenderer(a.meta_window?.title) === indice);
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
        this.visibilidad = null;     // la asigna la extensión (Visibilidad.tapado)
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
        this._vigilarEnergia();
        this._programar();
    }

    // Plan de energía (power-profiles-daemon): en «ahorro» el fondo se congela.
    _vigilarEnergia() {
        this._perfil = null;
        this._energia = null;
        this._energiaId = 0;
        this._cancelar = new Gio.Cancellable();
        Gio.DBusProxy.new_for_bus(Gio.BusType.SYSTEM, Gio.DBusProxyFlags.NONE, null,
            'org.freedesktop.UPower.PowerProfiles', '/org/freedesktop/UPower/PowerProfiles',
            'org.freedesktop.UPower.PowerProfiles', this._cancelar, (_o, res) => {
                try {
                    this._energia = Gio.DBusProxy.new_for_bus_finish(res);
                } catch (e) {
                    if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                        console.warn(`Lumen: no se pudo leer el plan de energía: ${e.message}`);
                    return;
                }
                const leerPerfil = () => {
                    this._perfil = this._energia?.get_cached_property('ActiveProfile')?.unpack() ?? null;
                    this._programar();
                };
                this._energiaId = this._energia.connect('g-properties-changed', leerPerfil);
                leerPerfil();
            });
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

    // Pausa global: manual, pantalla bloqueada o ahorro de energía (afecta a todos los monitores).
    _debePausar() {
        // Pausa manual del usuario: prevalece sobre todo lo demás.
        if (pausadoManual) return true;
        // Pantalla bloqueada: el fondo no se ve.
        if (Main.sessionMode.currentMode === 'unlock-dialog') return true;
        // Plan de energía «ahorro»: no gastar batería en el fondo.
        return this._config.pausarAhorro && this._perfil === 'power-saver';
    }

    // Pausa propia de cada monitor (índices de Main.layoutManager.monitors).
    _pausasMonitores() {
        const n = Main.layoutManager.monitors.length;
        // Vista general y cajón de apps: el fondo se ve, nunca se pausa.
        if (Main.overview.visible) return new Array(n).fill(false);
        const ws = global.workspace_manager.get_active_workspace();
        const ventanas = [];
        for (const w of ws.list_windows()) {
            if (esRenderer(w) || w.minimized || !w.showing_on_its_workspace()) continue;
            const normal = !w.skip_taskbar && TIPOS_NORMALES.includes(w.get_window_type());
            // Pantalla completa (juegos incluidos, aunque la ventana no sea «normal»): tapa el fondo.
            // Maximizada o que cubre el monitor: solo ventanas normales.
            ventanas.push({
                monitor: w.get_monitor(),
                fullscreen: !!w.fullscreen,
                tapa: normal && (w.is_maximized() || w.fullscreen || cubreMonitor(w)),
            });
        }
        // Mutter descarta una pantalla completa si hay una maximizada encima; el fondo sigue tapado igual.
        const fullscreenMon = [];
        for (let i = 0; i < n; i++) fullscreenMon.push(!!global.display.get_monitor_in_fullscreen(i));
        let foco = null;
        if (this._config.pausarConFoco) {
            const f = global.display.focus_window;
            if (f && !esRenderer(f) && f.appears_focused && !f.minimized && !f.skip_taskbar &&
                TIPOS_NORMALES.includes(f.get_window_type()))
                foco = {monitor: f.get_monitor()};
        }
        const tapado = [];
        for (let i = 0; i < n; i++) tapado.push(!!this.visibilidad?.tapadoEn(i));
        return pausaMonitores(n, {ventanas, foco, tapado, fullscreenMon,
            pausarConFoco: this._config.pausarConFoco, pausarMaximizada: this._config.pausarMaximizada});
    }

    _recalcular() {
        const g = this._debePausar();
        const mon = this._pausasMonitores();
        const clave = `${g}|${mon.join(',')}`;
        if (clave === this._ultimo) return;
        this._ultimo = clave;
        this._motor.fijarPausas(g, mon); // todo el estado deseado y un solo bombeo
    }

    recalcular() {
        this._programar();
    }

    fijarManual(pausado) {
        pausadoManual = pausado;
        this._programar();
    }

    destruir() {
        this.visibilidad = null;
        if (this._idleId) { GLib.source_remove(this._idleId); this._idleId = 0; }
        this._cancelar?.cancel();
        if (this._energia && this._energiaId) this._energia.disconnect(this._energiaId);
        this._energia = null;
        this._energiaId = 0;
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
// Región visible del fondo: resta las ventanas opacas de cada monitor y se la manda
// al motor (`visible <i> ...`). Solo escucha señales mientras la opción `solo_visible` esté activa.
// ---------------------------------------------------------------------------
class Visibilidad {
    constructor(config, motor, todosActores, alCambiarTapado) {
        // Estado por monitor (índice del shell): última orden enviada, `tapado` y tope de su retención.
        this._config = config;
        this._motor = motor;
        this._todosActores = todosActores;
        this._alCambiarTapado = alCambiarTapado;
        this._activa = false;
        this._senales = [];
        this._ventanas = new Map();   // Meta.Window -> ids de señales
        this._timerId = 0;            // trailing del throttle
        this._pendiente = false;
        this._tCalculo = 0;           // instante (ms) del último cálculo
        this._difId = 0;              // recálculo diferido tras animaciones
        this._animando = false;       // animación del shell en curso (espacio, maximizar...): región = todo
        this._grab = false;           // arrastre/redimensión interactivo en curso: región = todo
        // Por monitor: {ultimo: última orden enviada (para no repetir), tapado: true si no queda nada
        // visible (fuera de la vista general; al destapar se mantiene hasta que el motor confirma la
        // nueva región, para no reanudar pintando la vieja), retId: tope de esa retención}.
        this._mon = new Map();
        this.actualizarConfig();
    }

    _est(i) {
        let e = this._mon.get(i);
        if (!e) { e = {ultimo: null, tapado: false, retId: 0}; this._mon.set(i, e); }
        return e;
    }

    /** true si en el monitor `i` no queda nada visible del fondo. */
    tapadoEn(i) {
        return this._mon.get(i)?.tapado ?? false;
    }

    /** Aplica `config.soloVisible`: conecta o desconecta todo. */
    actualizarConfig() {
        if (this._config.soloVisible === this._activa) return;
        if (this._config.soloVisible) {
            this._activar();
        } else {
            this._desactivar();
            for (const i of [...this._mon.keys()]) {
                this._est(i).ultimo = 'todo';
                this._soltarTapado(i);
                this._motor.fijarVisible(i, 'todo');
            }
        }
    }

    _activar() {
        this._activa = true;
        const dp = global.display;
        const solicitar = () => this._solicitar();
        // Región `todo` mientras dura una animación del shell: get_frame_rect() ya da la
        // geometría final pero el actor aún se mueve y dejaría ver el búfer congelado.
        const animar = () => {
            this._animando = true;
            this._solicitar();
            this._diferir();
        };
        // Solo ventanas «de verdad» (menús y tooltips mapean sin tapar nada).
        const animarVentana = (_wm, actor) => {
            const t = actor?.meta_window?.get_window_type();
            if (t === Meta.WindowType.NORMAL || t === Meta.WindowType.DIALOG ||
                t === Meta.WindowType.MODAL_DIALOG)
                animar();
            else
                this._solicitar();
        };
        const con = (obj, senal, cb = solicitar) => {
            try {
                this._senales.push([obj, obj.connect(senal, cb)]);
            } catch (e) {
                console.warn(`Lumen: no se pudo conectar ${senal}: ${e.message}`);
            }
        };
        con(dp, 'in-fullscreen-changed');
        con(dp, 'window-entered-monitor');
        con(dp, 'window-left-monitor');
        con(dp, 'window-created', (_d, w) => { this._seguir(w); this._solicitar(); });
        // map y unminimize se emiten al empezar la animación: se vuelve a calcular al acabar.
        con(global.window_manager, 'map', animarVentana);
        con(global.window_manager, 'unminimize', animarVentana);
        // Maximizar, restaurar y tiling animan el actor ~250 ms.
        con(global.window_manager, 'size-change', animar);
        con(global.window_manager, 'size-changed', animar);
        con(dp, 'grab-op-begin', () => { this._grab = true; this._solicitar(); });
        con(dp, 'grab-op-end', () => {
            this._grab = false;
            this._solicitar();
            this._diferir();
        });
        con(global.window_manager, 'destroy');
        con(global.window_manager, 'minimize');
        con(global.window_manager, 'switch-workspace', animar); // durante el cambio, todo visible
        con(global.workspace_manager, 'active-workspace-changed');
        con(Main.layoutManager, 'monitors-changed');
        con(Main.overview, 'showing');
        con(Main.overview, 'hidden');
        con(Main.sessionMode, 'updated');
        for (const a of global.get_window_actors()) this._seguir(a.meta_window);
        this._solicitar();
    }

    _desactivar() {
        this._activa = false;
        for (const [obj, id] of this._senales) {
            try { obj.disconnect(id); } catch (_e) { /* ya desconectada */ }
        }
        this._senales = [];
        for (const [w, ids] of this._ventanas) {
            for (const id of ids) { try { w.disconnect(id); } catch (_e) { /* destruida */ } }
        }
        this._ventanas.clear();
        for (const k of ['_timerId', '_difId']) {
            if (this[k]) { GLib.source_remove(this[k]); this[k] = 0; }
        }
        for (const e of this._mon.values()) {
            if (e.retId) { GLib.source_remove(e.retId); e.retId = 0; }
        }
        this._pendiente = false;
        this._animando = false;
        this._grab = false;
    }

    // Seguimiento por ventana: moverla o redimensionarla cambia la región.
    _seguir(w) {
        if (!w || this._ventanas.has(w) || esRenderer(w)) return;
        const solicitar = () => this._solicitar();
        this._ventanas.set(w, [
            w.connect('position-changed', solicitar),
            w.connect('size-changed', solicitar),
            w.connect('unmanaged', () => {
                this._ventanas.delete(w); // la ventana ya no existe: sin disconnect
                this._solicitar();
            }),
        ]);
    }

    // Recálculo ~300 ms después (fin de animaciones de mapear/desminimizar/cambiar de espacio).
    _diferir() {
        if (this._difId) GLib.source_remove(this._difId);
        this._difId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ANIMACION_MS, () => {
            this._difId = 0;
            this._animando = false;
            this._solicitar();
            return GLib.SOURCE_REMOVE;
        });
    }

    // Como mucho un cálculo cada VISIBLE_MS: inmediato si ha pasado el intervalo; si no, uno
    // final diferido al cumplirse. Sin temporizador mientras no haya eventos.
    _solicitar() {
        if (!this._activa) return;
        if (this._timerId) { this._pendiente = true; return; }
        const resto = VISIBLE_MS - (GLib.get_monotonic_time() / 1000 - this._tCalculo);
        if (resto <= 0) {
            this._calcular();
            return;
        }
        this._timerId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, Math.ceil(resto), () => {
            this._timerId = 0;
            this._calcular();
            return GLib.SOURCE_REMOVE;
        });
    }

    _fijarTapado(i, v) {
        const e = this._est(i);
        if (v === e.tapado) return;
        e.tapado = v;
        this._alCambiarTapado?.();
    }

    _soltarTapado(i) {
        const e = this._est(i);
        if (e.retId) { GLib.source_remove(e.retId); e.retId = 0; }
        this._fijarTapado(i, false);
    }

    _calcular() {
        if (!this._activa) return;
        this._tCalculo = GLib.get_monotonic_time() / 1000;
        this._pendiente = false;
        const n = Main.layoutManager.monitors.length;
        // Monitores que ya no existen: soltar su estado (y la retención de su pausa).
        for (const i of [...this._mon.keys()]) {
            if (i < n) continue;
            this._soltarTapado(i);
            this._mon.delete(i);
        }
        for (let i = 0; i < n; i++) this._calcularMonitor(i);
        // Throttle: si llegaron eventos durante el cálculo no hace falta nada; el siguiente
        // _solicitar se difiere solo.
    }

    _calcularMonitor(i) {
        let orden;
        try {
            orden = this._orden(i);
        } catch (e) {
            console.warn(`Lumen: no se pudo calcular la región visible del monitor ${i}: ${e.message}`);
            orden = 'todo';
        }
        if (orden === null) return; // el motor aún no tiene ventana de este monitor: no enviar
        const est = this._est(i);
        const tapado = orden === 'nada' && !Main.overview.visible;
        if (tapado) {
            // Primero la pausa, luego la orden.
            if (est.retId) { GLib.source_remove(est.retId); est.retId = 0; }
            this._fijarTapado(i, true);
        }
        if (orden !== est.ultimo) {
            est.ultimo = orden;
            if (!tapado && est.tapado) {
                // Destapar: seguir pausado hasta que el motor confirme la región nueva (tope 300 ms).
                if (est.retId) GLib.source_remove(est.retId);
                est.retId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 300, () => {
                    est.retId = 0;
                    this._fijarTapado(i, false);
                    return GLib.SOURCE_REMOVE;
                });
                // Un aviso viejo no debe soltar un `tapado` posterior: solo vale si sigue siendo la última orden.
                this._motor.fijarVisible(i, orden, () => { if (est.ultimo === orden) this._soltarTapado(i); });
            } else {
                this._motor.fijarVisible(i, orden);
            }
        }
    }

    // Texto de la orden del monitor `i`, o null si todavía no hay ventana del motor para él.
    _orden(i) {
        const e = this._motor.indiceMotor(i);
        if (e < 0 || !this._todosActores().some(a => indiceRenderer(a.meta_window?.title) === e)) return null;
        if (Main.overview.visible || Main.sessionMode.currentMode === 'unlock-dialog' || this._animando || this._grab)
            return 'todo';
        const mon = global.display.get_monitor_geometry(i);
        const escala = global.display.get_monitor_scale(i) || 1;
        const marcos = [];
        for (const w of global.workspace_manager.get_active_workspace().list_windows()) {
            if (esRenderer(w) || w.minimized || w.is_override_redirect() || !w.showing_on_its_workspace())
                continue;
            const tipo = w.get_window_type();
            if (tipo === Meta.WindowType.DESKTOP || tipo === Meta.WindowType.DOCK) continue;
            // Actor ausente, translúcido o animándose (aparece/escala): aún no tapa del todo.
            // LIMITACIÓN: Mutter 51 no expone por GI si una ventana tiene alfa por píxel
            // (Meta.ShapedTexture/Meta.Window/Cogl no tienen is_opaque ni get_opaque_region), así
            // que una terminal con fondo translúcido pero actor a opacidad 255 se trata como
            // opaca y dejaría ver el fondo congelado a través. Solo se descarta lo detectable.
            const a = w.get_compositor_private();
            if (!a || !a.visible || a.scale_x !== 1 || a.scale_y !== 1) continue;
            const op = a.get_paint_opacity?.() ?? a.opacity;
            if (op < 255) continue;
            marcos.push(w.get_frame_rect());
        }
        // regionVisible ignora los marcos que no tocan este monitor.
        return regionVisible(mon, escala, marcos, MARGEN_VISIBLE, this._panelOpaco(mon));
    }

    // Rect del panel superior (lógico) si cubre del todo: visible, opaco y con fondo no translúcido
    // (algunas extensiones lo hacen transparente y entonces se vería el fondo). [] si dudoso.
    _panelOpaco(mon) {
        try {
            const caja = Main.layoutManager.panelBox;
            if (!caja?.visible || caja.get_paint_opacity() < 255) return [];
            const panel = Main.panel;
            if (!panel || panel.has_style_pseudo_class('overview')) return [];
            const c = panel.get_theme_node().get_background_color();
            const alfa = c.alpha ?? c.get_alpha?.();
            if (alfa !== 255) return [];
            const [x, y] = caja.get_transformed_position();
            const r = {x: Math.round(x), y: Math.round(y), width: Math.round(caja.width), height: Math.round(caja.height)};
            const dentro = r.x < mon.x + mon.width && r.x + r.width > mon.x &&
                r.y < mon.y + mon.height && r.y + r.height > mon.y;
            return dentro && r.width > 0 && r.height > 0 ? [r] : [];
        } catch (_e) {
            return []; // ante la duda el panel no tapa
        }
    }

    destruir() {
        this._desactivar();
        this._motor?.olvidarAvisoVisible();
        this._motor = null;
        this._alCambiarTapado = null;
        this._todosActores = null;
        this._config = null;
        this._mon.clear();
    }
}

// ---------------------------------------------------------------------------
// Botón del menú rápido: encendido = fondo animado en marcha (lógica automática);
// apagado = pausado manualmente.
// ---------------------------------------------------------------------------
const LumenToggle = GObject.registerClass(
class LumenToggle extends QuickMenuToggle {
    _init(extension, accion) {
        // Icono simbólico propio (instalado en ~/.local/share/icons): por
        // nombre, para que el shell lo recoloree según el tema.
        const icono = Gio.ThemedIcon.new_from_names(['lumen-symbolic', 'preferences-desktop-wallpaper-symbolic']);
        super._init({
            title: 'Fondo animado',
            gicon: icono,
            toggleMode: true,
            checked: !pausadoManual,
        });
        this.menu.setHeader(icono, 'Lumen');
        this.connect('notify::checked', () => accion.manual(!this.checked));
        this.menu.addAction('Siguiente escena', () => accion.siguiente());
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction('Opciones…', () => extension.openPreferences());
    }
});

const LumenIndicador = GObject.registerClass(
class LumenIndicador extends SystemIndicator {
    _init(extension, accion) {
        super._init();
        // Sin icono en la barra: solo el toggle (el indicador queda invisible).
        this.quickSettingsItems.push(new LumenToggle(extension, accion));
    }
});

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
        this._seguridadIds = new Set();

        // Lista sin filtrar: el override de get_window_actors oculta el motor al resto del shell,
        // pero la extensión necesita su actor para clonarlo.
        const origActores = Shell.Global.prototype.get_window_actors;
        this._todosActores = () => origActores.call(global);

        this._instalarOverrides();
        this._vigilarConfig();
        this._wmSenales.push([global.window_manager,
            global.window_manager.connect_after('map', (_wm, actor) => this._alMapear(actor))]);
        for (const a of this._todosActores()) this._gestionar(a.meta_window);
        this._asegurarMinimizada('enable');

        this._motor = new Motor(this._config.binario, tamanosMonitores(), Main.layoutManager.primaryIndex);
        this._pausa = new Pausa(this._config, this._motor);
        this._vis = new Visibilidad(this._config, this._motor, this._todosActores, () => this._pausa?.recalcular());
        this._pausa.visibilidad = this._vis;
        this._motor.alLegado = () => this._recargarFondos();
        this._indicador = new LumenIndicador(this, {
            manual: pausado => this._pausa?.fijarManual(pausado),
            siguiente: () => this._motor?.siguienteEscena(),
        });
        Main.panel.statusArea.quickSettings.addExternalIndicator(this._indicador);
        this._monitoresId = Main.layoutManager.connect('monitors-changed', () => {
            // Los fondos se rehacen solos (un clon por monitor, en FILL); el motor ajusta sus lienzos.
            this._motor?.fijarTamanos(tamanosMonitores(), Main.layoutManager.primaryIndex);
            // GNOME crea el fondo de un monitor nuevo antes de esta señal, cuando aún no tenía lienzo.
            this._engancharFondos(global.stage);
            this._programarRevision('monitors-changed');
        });

        if (Main.layoutManager._startingUp) {
            this._startupId = Main.layoutManager.connect('startup-complete', () => {
                Main.layoutManager.disconnect(this._startupId);
                this._startupId = 0;
                // Los fondos pueden haberse creado antes de instalar el override: rehacerlos.
                this._recargarFondos();
                this._motor.iniciar();
                this._asegurarMinimizada('startup-complete');
                this._programarRevision('startup-complete +2 s');
            });
        } else {
            this._recargarFondos();
            this._motor.iniciar();
            this._programarRevision('enable +2 s');
        }
    }

    disable() {
        if (!this._activa) return;
        this._activa = false;
        const paso = (nombre, f) => {
            try { f(); } catch (e) { console.warn(`Lumen: error en disable (${nombre}): ${e.message}`); }
        };
        try {
            paso('revisión', () => {
                for (const id of this._seguridadIds ?? []) GLib.source_remove(id);
                this._seguridadIds?.clear();
            });
            paso('startup', () => {
                if (this._startupId) Main.layoutManager.disconnect(this._startupId);
                this._startupId = 0;
            });
            paso('monitores', () => {
                if (this._monitoresId) Main.layoutManager.disconnect(this._monitoresId);
                this._monitoresId = 0;
            });
            paso('menú rápido', () => {
                this._indicador?.quickSettingsItems.forEach(i => i.destroy());
                this._indicador?.destroy();
            });
            this._indicador = null;
            paso('config', () => this._dejarDeVigilarConfig());
            paso('visibilidad', () => {
                if (this._pausa) this._pausa.visibilidad = null;
                this._vis?.destruir();
            });
            this._vis = null;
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
        this._vis?.actualizarConfig();
        this._pausa?.recalcular();
        if (cambioBin) {
            console.log(`Lumen: binario cambiado a ${nueva.binario}; reinicio el motor`);
            this._motor?.reiniciar(nueva.binario);
            this._recargarFondos(); // el binario nuevo puede atender más monitores que el anterior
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
            if (this._activa) this._engancharFondos(global.stage);
            return GLib.SOURCE_REMOVE;
        });
    }

    // Pone la capa a los fondos creados antes que nuestro override. GNOME activa las extensiones en
    // un orden que varía: Blur My Shell puede crear antes que Lumen el fondo que comparten la barra y
    // la vista general, y no lo rehace mientras alguien lo use.
    _engancharFondos(actor) {
        if (actor instanceof Meta.BackgroundActor) {
            this._ponerCapa(actor, actor.get_parent());
            return;
        }
        for (const hijo of actor.get_children()) this._engancharFondos(hijo);
    }

    _ponerCapa(actor, contenedor) {
        const lock = contenedor?.style_class?.includes('screen-shield-background') ?? false;
        if (lock || !this._monitorActivo(actor.monitor)) return;
        if ([...this._capas].some(c => c.esDe(actor))) return;
        this._capas.add(new CapaMonitor(actor, this._todosActores,
            () => this._motor?.indiceMotor(actor.monitor) ?? actor.monitor, c => this._capas?.delete(c)));
    }

    // Una capa por monitor que tenga lienzo en el motor (todos, salvo con un motor antiguo: solo el principal).
    _monitorActivo(indice) {
        if (this._motor) return this._motor.indiceMotor(indice) >= 0;
        return indice >= 0 && indice < Main.layoutManager.monitors.length;
    }

    // --- ventana del motor ---
    // Se mantiene minimizada para que no tape el escritorio. Un Clutter.Clone de su actor
    // sigue pintando aunque la ventana esté minimizada (comprobado en vivo; mismo mecanismo
    // que Hanabi), así que el clon necesita la ventana existente pero no visible.
    _alMapear(actor) {
        const w = actor.meta_window;
        if (w) this._gestionar(w);
        this._asegurarMinimizada('map');
        if (esRenderer(w)) for (const c of this._capas) c.intentar();
    }

    // Red de seguridad: si alguna ventana del motor (una por monitor) no está minimizada (p. ej. tras iniciar
    // sesión), la minimiza y deja constancia en el log.
    _asegurarMinimizada(momento) {
        try {
            for (const a of this._todosActores?.() ?? []) {
                const w = a.meta_window;
                if (!esRenderer(w)) continue;
                // Tras iniciar sesión la señal 'map' puede no llegar para el motor: gestionarla
                // y enganchar los clones aquí también, o el fondo se queda estático.
                this._gestionar?.(w);
                for (const c of this._capas ?? []) c.intentar();
                if (w.minimized) continue;
                console.warn(`Lumen: la ventana del motor no estaba minimizada (${momento}); minimizada`);
                w.minimize();
            }
        } catch (e) {
            console.warn(`Lumen: error al revisar la ventana del motor (${momento}): ${e.message}`);
        }
    }

    _programarRevision(momento, intento = 0, retardoMs = 2000) {
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, retardoMs, () => {
            this._seguridadIds?.delete(id);
            if (this._activa) {
                this._asegurarMinimizada(momento);
                // Ventanas que aún no han aparecido (monitor recién conectado, carrera con 'map'):
                // reintentar cada segundo, con tope.
                if (intento < MAX_REVISIONES && [...(this._capas ?? [])].some(c => c.pendiente()))
                    this._programarRevision(momento, intento + 1, 1000);
            }
            return GLib.SOURCE_REMOVE;
        });
        this._seguridadIds.add(id);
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
                self._ponerCapa(actor, this._container);
                return actor;
            };
        });
        // Menú de fondo (clic derecho): primera entrada «Siguiente fondo animado», solo en el
        // monitor activo. Los fondos se rehacen en enable/disable para que lo apliquen/quiten.
        inj.overrideMethod(Layout.LayoutManager.prototype, '_addBackgroundMenu', orig => {
            return function (bgManager) {
                orig.call(this, bgManager);
                try {
                    const actor = bgManager.backgroundActor;
                    const menu = actor?._backgroundMenu;
                    if (!menu || menu._lumenItem || !self._monitorActivo(bgManager._monitorIndex ?? actor.monitor))
                        return;
                    const item = new PopupMenu.PopupMenuItem('Siguiente fondo animado');
                    item.connect('activate', () => self._motor?.siguienteEscena());
                    menu.addMenuItem(item, 0);
                    menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem(), 1);
                    menu._lumenItem = item;
                } catch (e) {
                    console.warn(`Lumen: no se pudo añadir el item al menú de fondo: ${e.message}`);
                }
            };
        });
        // La ventana del motor se oculta en Alt-Tab, vista general, dock y lista de apps
        // (si no, sale como «Unknown»). Solo se ve, clonada, como fondo. Spec §12.
        inj.overrideMethod(Shell.Global.prototype, 'get_window_actors', orig => {
            return function () {
                return orig.call(this).filter(a => !esRenderer(a.meta_window));
            };
        });
        for (const proto of [Workspace.Workspace.prototype, WorkspaceThumbnail.WorkspaceThumbnail.prototype]) {
            inj.overrideMethod(proto, '_isOverviewWindow', orig => {
                return function (window) {
                    return esRenderer(window) ? false : orig.call(this, window);
                };
            });
        }
        inj.overrideMethod(Meta.Display.prototype, 'get_tab_list', orig => {
            return function (type, workspace) {
                return orig.call(this, type, workspace).filter(w => !esRenderer(w));
            };
        });
        inj.overrideMethod(Shell.WindowTracker.prototype, 'get_window_app', orig => {
            return function (window) {
                return esRenderer(window) ? null : orig.call(this, window);
            };
        });
        inj.overrideMethod(Shell.App.prototype, 'get_windows', orig => {
            return function () {
                return orig.call(this).filter(w => !esRenderer(w));
            };
        });
        inj.overrideMethod(Shell.App.prototype, 'get_n_windows', _orig => {
            return function () {
                return this.get_windows().length;
            };
        });
        inj.overrideMethod(Shell.AppSystem.prototype, 'get_running', orig => {
            return function () {
                return orig.call(this).filter(app => app.get_n_windows() > 0);
            };
        });
    }
}
