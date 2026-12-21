#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain300e: artistas parecidos desde Deezer (API pública, sin clave).

Completa en la caché solo los artistas que no tienen parecidos. Lo que ya se había
guardado de Last.fm se conserva; Last.fm ya no se consulta (queda para scrobble).
"""
import json
import os
import sys
import time
import unicodedata
import urllib.parse
import urllib.request

from genius_config import DATABASE, CACHE, open_database, read_json, write_json

API = 'https://api.deezer.com'
PAUSA = 0.12  # muy por debajo del límite de Deezer (50 consultas cada 5 s)


class SinServicio(Exception):
    pass


def normal(texto):
    base = unicodedata.normalize('NFKD', texto.casefold())
    return ''.join(c for c in base if c.isalnum())


def principal(artista):
    for sep in (' feat. ', ' feat ', ' ft. ', ' & ', ', ', ' x ', ' y '):
        artista = artista.split(sep)[0]
    return artista.strip()


def pedir(ruta, **params):
    url = f'{API}/{ruta}?{urllib.parse.urlencode(params)}'
    for intento in range(3):
        try:
            peticion = urllib.request.Request(url, headers={'User-Agent': 'Sustain-AFC/Genius'})
            with urllib.request.urlopen(peticion, timeout=20) as respuesta:
                datos = json.load(respuesta)
            time.sleep(PAUSA)
            if 'error' not in datos:
                return datos
            if datos['error'].get('code') != 4:  # 4 = cuota: esperar y reintentar
                return {}
        except (OSError, ValueError):
            pass
        time.sleep(3 * (intento + 1))
    raise SinServicio


def parecidos(artista):
    """El nombre completo (p. ej. AC/DC) y, si no sale nada, el primer artista de "A/B"."""
    lista = de_artista(artista)
    primero = artista.split('/')[0].split(' featuring ')[0].strip()
    return lista or (de_artista(primero) if primero != artista else [])


def de_artista(artista):
    """[(nombre, afinidad)] por orden de Deezer; [] si no hay coincidencia exacta."""
    hallados = pedir('search/artist', q=artista, limit=5).get('data', [])
    mismos = [a for a in hallados if normal(a['name']) == normal(artista)]
    if not mismos:
        return []
    elegido = max(mismos, key=lambda a: a.get('nb_fan', 0))
    lista = pedir(f"artist/{elegido['id']}/related", limit=40).get('data', [])
    # Deezer solo ordena: la afinidad baja de 1.0 a 0.2 según el puesto.
    return [(a['name'], round(max(0.2, 1.0 - 0.025 * i), 3)) for i, a in enumerate(lista)]


def main():
    os.makedirs(os.path.dirname(CACHE), exist_ok=True)
    cache = read_json(CACHE) if os.path.exists(CACHE) else {}
    artistas = cache.setdefault('artistas', {})
    probados = cache.setdefault('deezer', {})
    con = open_database(DATABASE)
    filas = con.execute("SELECT DISTINCT artist FROM tracks WHERE is_missing = 0 AND artist IS NOT NULL").fetchall()
    con.close()
    pendientes = sorted({principal(a) for a, in filas if principal(a)})
    pendientes = [a for a in pendientes if not artistas.get(a) and a not in probados]
    hechas = fallos = 0
    for artista in pendientes:
        try:
            lista = parecidos(artista)
        except SinServicio:
            fallos += 1
            if fallos >= 3:  # sin red o Deezer caído: no detener Genius
                break
            continue
        fallos = 0
        artistas[artista] = lista
        probados[artista] = len(lista)
        hechas += 1
        if hechas % 50 == 0:
            write_json(CACHE, cache)
    write_json(CACHE, cache)
    print(f'Deezer: {hechas} de {len(pendientes)} artistas pendientes consultados')
    return 1 if fallos >= 3 else 0


if __name__ == '__main__':
    sys.exit(main())
