use std::io::Read;
use std::path::Path;

/// Lee un archivo regular de hasta `max` bytes. Para entradas no confiables:
/// rechaza lo que no sea un archivo regular (FIFO, dispositivos) y no confía
/// en el tamaño de los metadatos (lee como mucho `max + 1` bytes).
pub fn leer_limitado(ruta: &Path, max: u64) -> Result<Vec<u8>, String> {
    let meta =
        std::fs::metadata(ruta).map_err(|e| format!("no se pudo leer {}: {e}", ruta.display()))?;
    if !meta.is_file() {
        return Err(format!("{} no es un archivo regular", ruta.display()));
    }
    let f = std::fs::File::open(ruta)
        .map_err(|e| format!("no se pudo leer {}: {e}", ruta.display()))?;
    let mut buf = Vec::new();
    f.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("no se pudo leer {}: {e}", ruta.display()))?;
    if buf.len() as u64 > max {
        let limite = if max.is_multiple_of(1 << 20) {
            format!("{} MiB", max >> 20)
        } else {
            format!("{max} bytes")
        };
        return Err(format!("{} supera {limite}, se ignora", ruta.display()));
    }
    Ok(buf)
}
