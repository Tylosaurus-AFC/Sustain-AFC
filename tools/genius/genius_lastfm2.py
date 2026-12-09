#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_lastfm2.py; entradas y uso en README.md."""
import json
import os
import sqlite3
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from genius_lastfm import BASE, CACHE, pedir
from genius_config import api_key, open_database, read_json, write_json  # noqa: E402


def main():
    api_key()
    cache = read_json(CACHE) if os.path.exists(CACHE) else {}
    cache.setdefault('artista_completo', {})
    cache.setdefault('tags_cancion', {})
    con = open_database(BASE)
    filas = con.execute("SELECT DISTINCT artist, title FROM tracks WHERE is_missing = 0 AND artist IS NOT NULL "
                        "AND title IS NOT NULL").fetchall()
    con.close()
    artistas = sorted({ar for ar, _ in filas})
    hechas = 0

    def guardar():
        write_json(CACHE, cache)

    for ar in artistas:
        if ar in cache['artista_completo']:
            continue
        info = pedir('artist.getinfo', artist=ar)
        if info is None:
            continue
        a = (info or {}).get('artist') or {}
        tags = [(t['name'].lower(), 100 - 10 * i) for i, t in enumerate((a.get('tags') or {}).get('tag', []) or [])]
        sim = pedir('artist.getsimilar', artist=ar) or {}
        cache['artista_completo'][ar] = {
            'nombre': a.get('name'),
            'oyentes': int(((a.get('stats') or {}).get('listeners')) or 0),
            'tags': tags,
            'similares': [(x['name'], float(x.get('match', 0)))
                          for x in (sim.get('similarartists', {}) or {}).get('artist', [])],
        }
        hechas += 1
        if hechas % 100 == 0:
            guardar()
            print(f'artistas: {len(cache["artista_completo"])}/{len(artistas)}', flush=True)
    guardar()
    for ar, ti in filas:
        clave = f'{ar}\x1f{ti}'
        if clave in cache['tags_cancion']:
            continue
        d = pedir('track.gettoptags', artist=ar, track=ti)
        if d is None:
            continue
        cache['tags_cancion'][clave] = [(x['name'].lower(), int(x.get('count', 0)))
                                        for x in (d.get('toptags', {}) or {}).get('tag', [])[:20]]
        hechas += 1
        if hechas % 200 == 0:
            guardar()
            print(f'canciones: {len(cache["tags_cancion"])}/{len(filas)}', flush=True)
    guardar()
    print(f'listo: artistas {len(cache["artista_completo"])}, canciones {len(cache["tags_cancion"])} '
          f'({sum(1 for v in cache["tags_cancion"].values() if v)} con tags)')


if __name__ == '__main__':
    main()
