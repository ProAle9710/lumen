// Modos de la capa `ascii` y sus parámetros editables (puro, sin dependencias de gi).
// Los rangos y valores por defecto son los del motor (crates/lumen-core/src/capa/ascii/*.rs);
// modos.test.js comprueba que no falte ningún modo ni sobre ninguna clave.

const real = (clave, titulo, min, max, paso, def) => ({clase: 'real', clave, titulo, min, max, paso, def});
const entero = (clave, titulo, min, max, def) => ({clase: 'entero', clave, titulo, min, max, paso: 1, def});
const si = (clave, titulo, def) => ({clase: 'si', clave, titulo, def});
// opciones: [[valor en el archivo, texto], ...]
const opcion = (clave, titulo, opciones, def) => ({clase: 'opcion', clave, titulo, opciones, def});
const par = (clave, titMin, titMax, min, max, paso, def) => ({clase: 'par', clave, titMin, titMax, min, max, paso, def});
const centro = (def = [0.5, 0.5]) => ({clase: 'centro', clave: 'centro', def});

const LADO = opcion('lado', 'Lado', [['derecha', 'Derecha'], ['izquierda', 'Izquierda']], 'derecha');
const ESTRELLAS = si('estrellas', 'Estrellas', true);
const velocidad = (def = 1, max = 10) => real('velocidad', 'Velocidad (0 = quieto)', 0, max, 0.05, def);

export const MODOS = [
    {id: 'acuario', titulo: 'Acuario', params: [
        entero('peces', 'Peces', 0, 40, 5), entero('banco', 'Peces del banco', 0, 40, 12),
        entero('algas', 'Algas', 0, 40, 7), si('burbujas', 'Burbujas', true),
        si('rayos', 'Rayos de luz', false), real('suelo', 'Altura de la arena', 0.5, 1, 0.01, 0.88), velocidad()]},
    {id: 'aurora', titulo: 'Aurora', params: [
        entero('bandas', 'Cortinas', 1, 4, 3), real('montanas', 'Altura de las montañas', 0.45, 0.78, 0.01, 0.7),
        si('reflejo', 'Reflejo', false), ESTRELLAS, velocidad()]},
    {id: 'ciudad', titulo: 'Ciudad', params: [
        real('horizonte', 'Horizonte', 0.4, 0.75, 0.01, 0.58),
        real('densidad', 'Ventanas encendidas', 0.05, 0.95, 0.01, 0.6), si('tren', 'Tren', true),
        real('periodo_tren', 'Segundos entre trenes', 5, 600, 1, 40), ESTRELLAS, si('luna', 'Luna', true), velocidad(1, 4)]},
    {id: 'faro', titulo: 'Faro', params: [
        real('velocidad', 'Giro del haz (vueltas/min)', 0, 60, 0.5, 4),
        real('horizonte', 'Horizonte', 0.3, 0.7, 0.01, 0.55),
        real('deslumbrar', 'Deslumbramiento', 0, 1, 0.05, 1), LADO, ESTRELLAS]},
    {id: 'fuego', titulo: 'Fuego', params: [
        real('ancho', 'Ancho', 0.05, 1, 0.01, 0.35), real('altura', 'Altura de las llamas', 0.05, 1, 0.01, 0.45),
        real('base', 'Altura de la base', 0.3, 1, 0.01, 0.78), si('chispas', 'Chispas', true), velocidad()]},
    {id: 'lava', titulo: 'Lava', params: [
        entero('gotas', 'Gotas', 1, 12, 6), real('tamano', 'Tamaño', 0.03, 0.2, 0.005, 0.12), velocidad(0.15, 5)]},
    {id: 'medusas', titulo: 'Medusas', params: [
        entero('medusas', 'Medusas', 1, 8, 4), real('tamano', 'Tamaño', 0.02, 0.3, 0.005, 0.09), velocidad()]},
    {id: 'newton', titulo: 'Cuna de Newton', params: [
        entero('bolas', 'Bolas', 3, 7, 5), real('tamano', 'Tamaño', 0.01, 0.2, 0.005, 0.085),
        centro(), velocidad()]},
    {id: 'nudo', titulo: 'Nudo', params: [
        real('radio', 'Radio', 0.02, 1, 0.01, 0.35), real('tubo', 'Grosor del tubo', 0.15, 0.8, 0.01, 0.42),
        centro([0.5, 0.45]), velocidad(0.35)]},
    {id: 'oceano', titulo: 'Océano', params: [
        real('horizonte', 'Horizonte', 0.1, 0.9, 0.01, 0.4), real('altura', 'Altura de las olas', 0, 0.25, 0.01, 0.12),
        si('luna', 'Luna', true), velocidad()]},
    {id: 'planeta', titulo: 'Planeta', params: [
        real('radio', 'Radio', 0.02, 1, 0.01, 0.38),
        opcion('superficie', 'Superficie', [['tierra', 'La Tierra'], ['ruido', 'Inventada']], 'tierra'),
        si('nubes', 'Nubes', true), real('nubes_cobertura', 'Cantidad de nubes (solo la Tierra)', 0, 1, 0.01, 0.28),
        centro(), velocidad(0.12)]},
    {id: 'plasma', titulo: 'Plasma', params: [
        real('escala_plasma', 'Tamaño de las ondas (celdas)', 1, 500, 1, 18),
        real('umbral', 'Umbral (por debajo, vacío)', 0, 1, 0.01, 0.45), velocidad(0.15)]},
    {id: 'saturno', titulo: 'Saturno', params: [
        real('radio', 'Radio', 0.02, 0.45, 0.01, 0.18), real('inclinacion', 'Inclinación (grados)', -60, 60, 1, 10),
        entero('lunas', 'Lunas', 0, 4, 3), centro([0.5, 0.45]), velocidad()]},
    {id: 'solidos', titulo: 'Sólidos', params: [
        real('radio', 'Radio', 0.02, 1, 0.01, 0.33), entero('cambio', 'Segundos por figura', 5, 3600, 25),
        centro(), velocidad(0.35)]},
    {id: 'tormenta', titulo: 'Tormenta', params: [
        real('horizonte', 'Horizonte', 0.35, 0.75, 0.01, 0.6), real('lluvia', 'Lluvia', 0, 1, 0.05, 0.6),
        real('relampagos', 'Relámpagos por minuto', 0, 20, 0.5, 6),
        real('viento', 'Viento (− izquierda, + derecha)', -1, 1, 0.05, -0.3), velocidad(1, 3)]},
    {id: 'toro', titulo: 'Toro', params: [real('radio', 'Radio', 0.02, 1, 0.01, 0.35), centro(), velocidad(0.35)]},
    {id: 'velero', titulo: 'Velero', params: [
        real('horizonte', 'Horizonte', 0.3, 0.7, 0.01, 0.58), LADO, ESTRELLAS,
        si('fugaces', 'Estrellas fugaces', true), velocidad(1, 4)]},
    {id: 'campo', titulo: 'Campo (nubes)', params: [
        real('escala_ruido', 'Tamaño de las nubes (celdas)', 1, 500, 1, 12),
        real('umbral', 'Umbral (por debajo, vacío)', 0, 1, 0.01, 0.35),
        real('velocidad', 'Velocidad (pantalla/s)', 0, 10, 0.005, 0.03)]},
    {id: 'lluvia', titulo: 'Lluvia', params: [
        real('densidad', 'Densidad de columnas', 0, 1, 0.01, 0.25),
        par('velocidad', 'Velocidad mínima (celdas/s)', 'Velocidad máxima (celdas/s)', 0.1, 200, 0.1, [3, 9]),
        entero('estela', 'Longitud de la estela (celdas)', 2, 60, 14),
        real('cambio', 'Cambio de carácter (s)', 0.05, 60, 0.05, 0.6)]},
    // Modos sin escena de ejemplo: solo se ofrecen los ajustes comunes.
    {id: 'vida', titulo: 'Vida', params: []},
    {id: 'cerebro', titulo: 'Cerebro de Brian', params: []},
    {id: 'hormiga', titulo: 'Hormiga de Langton', params: []},
    {id: 'elemental', titulo: 'Autómata elemental', params: []},
    {id: 'ciclico', titulo: 'Cíclico', params: []},
    {id: 'reaccion', titulo: 'Reacción-difusión', params: []},
    {id: 'interferencia', titulo: 'Interferencia', params: []},
    {id: 'laberinto', titulo: 'Laberinto', params: []},
];

export const buscarModo = id => MODOS.find(m => m.id === id) ?? null;
