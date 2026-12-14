#!/usr/bin/env python3
"""Genera la máscara de la Tierra (tierra.bin) para la escena `planeta`.

Uso: python3 -I tools/tierra_mascara.py <ne_50m_land.geojson> <salida.bin>

Entrada: Natural Earth 1:50m land (dominio público), descargable de
https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_50m_land.geojson
Se trata como dato no confiable: solo se parsea como JSON.

Rejilla de 720x360 celdas (0,5 grados): fila 0 = lat 90 ... fila 359 = lat -90;
columna 0 = lon -180 ... columna 719 = lon 180. Se clasifica el centro de cada
celda con regla par-impar sobre todos los anillos (los agujeros quedan como agua).

Valores por celda (2 bits): 0 = mar, 1 = tierra, 2 = hielo (tierra con
lat < -60, o del polígono de Groenlandia). Salida: 4 celdas por byte (la primera en
los 2 bits bajos), fila mayor, 64 800 bytes.
"""
import json
import math
import sys

W, H = 720, 360
PASO = 180.0 / H  # 0,5 grados


def error(msg):
    sys.exit(f"tierra_mascara: {msg}")


def rechaza_constante(nombre):
    raise ValueError(f"constante no válida en el JSON: {nombre}")


def numero(v):
    if isinstance(v, bool) or not isinstance(v, (int, float)) or not math.isfinite(v):
        error(f"coordenada no numérica o no finita: {v!r}")
    return float(v)


def poligonos(geo):
    """Lista de polígonos; cada uno es una lista de anillos (listas de (lon, lat))
    cerrados. El primer anillo de cada polígono es el exterior."""
    if not isinstance(geo, dict) or not isinstance(geo.get("features"), list):
        error("se esperaba una FeatureCollection con 'features'")
    res = []
    for f in geo["features"]:
        g = f.get("geometry") if isinstance(f, dict) else None
        if not isinstance(g, dict):
            error("feature sin 'geometry'")
        t, c = g.get("type"), g.get("coordinates")
        if t == "Polygon":
            polis = [c]
        elif t == "MultiPolygon":
            polis = c
        else:
            error(f"geometría no soportada: {t!r}")
        if not isinstance(polis, list):
            error("'coordinates' debe ser una lista")
        for poli in polis:
            if not isinstance(poli, list) or not poli:
                error("polígono mal formado")
            anillos_poli = []
            for anillo in poli:
                if not isinstance(anillo, list) or len(anillo) < 3:
                    error("anillo con menos de 3 puntos")
                pts = []
                for p in anillo:
                    if not isinstance(p, list) or len(p) < 2:
                        error("punto mal formado (se esperaba [lon, lat])")
                    pts.append((numero(p[0]), numero(p[1])))
                if pts[0] != pts[-1]:
                    pts.append(pts[0])  # anillo sin cerrar: se añade la arista final
                for (xa, _), (xb, _) in zip(pts, pts[1:]):
                    if abs(xb - xa) > 180.0:
                        error("arista con |Δlon| > 180: antimeridiano no soportado")
                anillos_poli.append(pts)
            res.append(anillos_poli)
    return res


def contiene(ring, lon, lat):
    """Punto en anillo (par-impar)."""
    dentro = False
    for (x1, y1), (x2, y2) in zip(ring, ring[1:]):
        if (y1 <= lat) != (y2 <= lat):
            if lon < x1 + (lat - y1) * (x2 - x1) / (y2 - y1):
                dentro = not dentro
    return dentro


def aristas_por_fila(rings):
    """Para cada fila, las aristas (x1, y1, x2, y2) que cruzan su latitud central."""
    filas = [[] for _ in range(H)]
    for ring in rings:
        for i in range(len(ring) - 1):
            x1, y1 = ring[i]
            x2, y2 = ring[i + 1]
            if y1 == y2:
                continue
            ymin, ymax = (y1, y2) if y1 < y2 else (y2, y1)
            # Filas con ymin <= lat_fila < ymax; lat_fila = 90 - (r + 0,5) * PASO.
            r_lo = (90.0 - ymax) / PASO - 0.5
            r_hi = (90.0 - ymin) / PASO - 0.5
            ini = max(int(r_lo // 1) + 1, 0)
            fin = min(int(r_hi // 1), H - 1)
            for r in range(ini, fin + 1):
                filas[r].append((x1, y1, x2, y2))
    return filas


def rasteriza(rings):
    """Rejilla W*H de 0/1: centro de celda dentro de los anillos (par-impar)."""
    filas = aristas_por_fila(rings)
    celdas = bytearray(W * H)
    for r in range(H):
        lat = 90.0 - (r + 0.5) * PASO
        xs = []
        for x1, y1, x2, y2 in filas[r]:
            xs.append(x1 + (lat - y1) * (x2 - x1) / (y2 - y1))
        xs.sort()
        for a, b in zip(xs[0::2], xs[1::2]):
            # Columnas cuyo centro (-180 + (c + 0,5) * PASO) cae en [a, b).
            c0 = max(int((a + 180.0) / PASO) - 1, 0)
            c1 = min(int((b + 180.0) / PASO) + 1, W - 1)
            for c in range(c0, c1 + 1):
                lon = -180.0 + (c + 0.5) * PASO
                if a <= lon < b:
                    celdas[r * W + c] ^= 1
    return celdas


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    try:
        with open(sys.argv[1], encoding="utf-8") as f:
            geo = json.load(f, parse_constant=rechaza_constante)
    except (OSError, ValueError) as e:
        error(f"no se pudo leer {sys.argv[1]}: {e}")
    polis = poligonos(geo)
    celdas = rasteriza([a for poli in polis for a in poli])
    # Groenlandia: el polígono cuyo anillo exterior contiene (72 N, 40 O).
    groen = [poli for poli in polis if contiene(poli[0], -40.0, 72.0)]
    if len(groen) != 1:
        error(f"se esperaba un único polígono de Groenlandia, hay {len(groen)}")
    en_groen = rasteriza(groen[0])
    for r in range(H):
        lat = 90.0 - (r + 0.5) * PASO
        for c in range(W):
            i = r * W + c
            if celdas[i] and (lat < -60.0 or en_groen[i]):
                celdas[i] = 2
    out = bytearray(W * H // 4)
    for i, v in enumerate(celdas):
        out[i // 4] |= v << (2 * (i % 4))
    assert len(out) == 64800, len(out)
    with open(sys.argv[2], "wb") as f:
        f.write(out)
    # Porcentajes ponderados por área real (cos lat) y por celdas de la rejilla.
    tot = tie = hie = 0.0
    for r in range(H):
        w = math.cos(math.radians(90.0 - (r + 0.5) * PASO))
        fila = celdas[r * W:(r + 1) * W]
        tot += w * W
        tie += w * (fila.count(1) + fila.count(2))
        hie += w * fila.count(2)
    print(f"superficie real: tierra {100 * tie / tot:.2f} % (de ella hielo {100 * hie / tot:.2f} % del globo)")
    n = len(celdas)
    print(f"por celdas: tierra {100 * celdas.count(1) / n:.2f} %  hielo {100 * celdas.count(2) / n:.2f} %")


if __name__ == "__main__":
    main()
