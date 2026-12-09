#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_lastfm.py; entradas y uso en README.md."""
import json
import os
import sqlite3
import sys
import time
import urllib.parse
import urllib.request

from genius_config import DATABASE as BASE, CACHE, api_key, open_database, read_json, write_json
PAUSA = 0.26


def pedir(metodo, **params):
    clave = api_key()
    q = urllib.parse.urlencode({'method': metodo, 'api_key': clave, 'format': 'json', 'autocorrect': 1,
                                'limit': 100, **params})
    for intento in range(5):
        try:
            req = urllib.request.Request(f'https://ws.audioscrobbler.com/2.0/?{q}',
                                         headers={'User-Agent': 'Sustain-AFC/Genius'})
            with urllib.request.urlopen(req, timeout=30) as response:
                datos = json.load(response)
            time.sleep(PAUSA)
            return datos
        except urllib.error.HTTPError as e:
            if e.code in (400, 404):
                return {}
            time.sleep(10 * (intento + 1))
        except Exception:
            time.sleep(10 * (intento + 1))
    return None


def principal(artista):
    for sep in (' feat. ', ' feat ', ' ft. ', ' & ', ', ', ' x ', ' y '):
        artista = artista.split(sep)[0]
    return artista.strip()


def main():
    api_key()  # Fallar antes de iterar si el usuario no configuró su clave.
    a = sys.argv[1:]
    maximo = int(a[a.index('--maximo') + 1]) if '--maximo' in a else 10**9
    os.makedirs(os.path.dirname(CACHE), exist_ok=True)
    cache = read_json(CACHE) if os.path.exists(CACHE) else {}
    cache.setdefault('artistas', {})
    cache.setdefault('canciones', {})
    con = open_database(BASE)
    filas = con.execute("SELECT DISTINCT artist, title FROM tracks WHERE is_missing = 0 AND artist IS NOT NULL "
                        "AND title IS NOT NULL ORDER BY artist").fetchall()
    con.close()
    artistas = sorted({principal(ar) for ar, _ in filas if principal(ar)})
    hechas = 0

    def guardar():
        write_json(CACHE, cache)

    for ar in artistas:
        if ar in cache['artistas'] or hechas >= maximo:
            continue
        d = pedir('artist.getsimilar', artist=ar)
        if d is None:
            continue
        cache['artistas'][ar] = [(x['name'], float(x.get('match', 0)))
                                 for x in (d.get('similarartists', {}) or {}).get('artist', [])]
        hechas += 1
        if hechas % 50 == 0:
            guardar()
            print(f'artistas: {len(cache["artistas"])}/{len(artistas)}', flush=True)
    guardar()
    # Tags por artista (subgénero, escena, idioma, estilo): artist.getTopTags.
    cache.setdefault('tags_artista', {})
    for ar in artistas:
        if ar in cache['tags_artista'] or hechas >= maximo:
            continue
        d = pedir('artist.gettoptags', artist=ar)
        if d is None:
            continue
        cache['tags_artista'][ar] = [(x['name'].lower(), int(x.get('count', 0)))
                                     for x in (d.get('toptags', {}) or {}).get('tag', [])[:30]]
        hechas += 1
        if hechas % 100 == 0:
            guardar()
            print(f'tags: {len(cache["tags_artista"])}/{len(artistas)}', flush=True)
    guardar()
    if '--solo-artistas' not in a:
        for ar, ti in filas:
            clave = f'{principal(ar)}\x1f{ti}'
            if clave in cache['canciones'] or hechas >= maximo:
                continue
            d = pedir('track.getsimilar', artist=principal(ar), track=ti)
            if d is None:
                continue
            cache['canciones'][clave] = [(x['artist']['name'], x['name'], float(x.get('match', 0)))
                                         for x in (d.get('similartracks', {}) or {}).get('track', [])]
            hechas += 1
            if hechas % 100 == 0:
                guardar()
                print(f'canciones: {len(cache["canciones"])}/{len(filas)}', flush=True)
        guardar()
    con_datos = sum(1 for v in cache['artistas'].values() if v)
    print(f'listo: artistas {len(cache["artistas"])} ({con_datos} con similares); canciones '
          f'{len(cache["canciones"])} ({sum(1 for v in cache["canciones"].values() if v)} con similares)')


if __name__ == '__main__':
    main()
