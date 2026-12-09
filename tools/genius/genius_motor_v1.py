#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_motor_v1.py; entradas y uso en README.md."""
import collections
import json
import math
import os
import random
import re
import sqlite3
import statistics
import sys
import unicodedata

from genius_config import DATABASE as BASE, CACHE as LASTFM, open_database, read_json

# Sustain300e: la popularidad no cuenta (una canción poco escuchada entra si encaja).
PESOS = {'acustica': 0.28, 'lf_cancion': 0.28, 'lf_artista': 0.21, 'genero': 0.17, 'epoca': 0.06}
FAMILIAS = [
    {'rock', 'alternativa', 'alternativo', 'rock en espanol', 'alternativa y rock en espanol', 'metal', 'hard rock',
     'punk', 'indie'},
    {'pop', 'pop latino', 'latina', 'pop en espanol', 'baladas y boleros', 'cantautores', 'folk y cantautores'},
    {'urbano latino', 'hip hop y rap', 'hip-hop/rap', 'rap', 'reggaeton', 'r&b y soul', 'r&b/soul'},
    {'regional mexicano', 'musica mexicana', 'tropical', 'cumbia', 'salsa', 'banda', 'nortena', 'latina'},
    {'electronica y dance', 'electronica', 'dance', 'house'},
]
VERSION = re.compile(r'\b(en vivo|live|ao vivo|directo|remix|rmx|mix\b|acustic|acoustic|unplugged|instrumental|'
                     r'karaoke|sped up|slowed)', re.I)


def n(s):
    s = unicodedata.normalize('NFKD', (s or '').lower())
    s = ''.join(c for c in s if not unicodedata.combining(c))
    s = re.sub(r'\(.*?\)|\[.*?\]', '', s)
    s = re.split(r'\s-\s|\b(?:feat|ft)\b\.?', s)[0]
    return re.sub(r'[^a-z0-9]', '', s)


def sin_acento(s):
    s = unicodedata.normalize('NFKD', (s or '').lower())
    return ''.join(c for c in s if not unicodedata.combining(c)).strip()


def principal(artista):
    a = artista or ''
    for sep in (' feat. ', ' feat ', ' ft. ', ' & ', ', ', ' x ', ' y '):
        a = a.split(sep)[0]
    return a.strip()


def version(t):
    m = VERSION.search(f"{t['title']} {t['album'] or ''}")
    return m.group(1).lower() if m else ''


def cargar():
    con = open_database(BASE)
    pistas = {}
    for r in con.execute(
            "SELECT t.id, t.title, t.artist, t.album, t.album_artist, t.genre, t.year, t.duration_seconds, t.rating, "
            "t.play_count, t.skip_count, t.bpm_hundredths, a.integrated_lufs, a.loudness_range_lu, a.onset_rate_hz, "
            "a.low_band_ratio, a.mid_band_ratio, a.high_band_ratio, a.low_band_variation, a.tonalness "
            "FROM tracks t LEFT JOIN track_acoustics a ON a.track_id = t.id "
            "WHERE t.is_missing = 0 AND cast(t.relative_path as text) NOT LIKE '%.m4v'"):
        (tid, ti, ar, al, aa, ge, yr, du, ra, pc, sc, bpm, *ac) = r
        bpmv = math.log(bpm / 100) if bpm else None
        pistas[tid] = {'id': tid, 'title': ti or '', 'artist': ar or '', 'album': al, 'album_artist': aa,
                       'genre': sin_acento(ge), 'year': yr, 'dur': du or 0, 'rating': ra or 0, 'plays': pc or 0,
                       'skips': sc or 0, 'vec': None if ac[0] is None else ac + [bpmv]}
    con.close()
    # z-score por dimensión (las que faltan quedan fuera)
    dims = len(next((p['vec'] for p in pistas.values() if p['vec']), [None] * 9))
    medias, desv = [], []
    for i in range(dims):
        vals = [p['vec'][i] for p in pistas.values() if p['vec'] and p['vec'][i] is not None]
        medias.append(statistics.fmean(vals) if vals else 0)
        desv.append((statistics.pstdev(vals) or 1) if vals else 1)
    for p in pistas.values():
        if p['vec']:
            p['z'] = [None if v is None else (v - medias[i]) / desv[i] for i, v in enumerate(p['vec'])]
        else:
            p['z'] = None
        p['pa'] = n(principal(p['artist']))
        p['nt'] = n(p['title'])
        p['ver'] = version(p)
        p['alb'] = n(p['album'] or '') + '|' + n(p['album_artist'] or p['artist'])
    # Idioma por artista (sus títulos y álbumes): cambiar de inglés a español a media lista se siente brusco.
    votos = collections.defaultdict(list)
    for p in pistas.values():
        votos[p['pa']].append(es_espanol(f"{p['title']} {p['album'] or ''}"))
    for p in pistas.values():
        v = [x for x in votos[p['pa']] if x is not None]
        p['lang'] = None if not v else ('es' if sum(v) / len(v) >= 0.35 else 'en')
    return pistas


ESPANOL = set('de la el los las que y en mi tu te me no se un una por para con sin amor corazón corazon vida '
              'quiero eres soy todo nada cuando como donde sólo solo más mas noche besos beso olvidar volver '
              'otra vez siempre nunca dime ya qué tú él ella'.split())
INGLES = set("the you i me my your love is are of and in to on for with it be all dont im we night baby "
             "heart time never what so this that girl boy feel".split())


def es_espanol(texto):
    t = sin_acento(texto)
    palabras = re.findall(r"[a-zñ]+", t.replace("'", ''))
    es = sum(1 for w in palabras if w in ESPANOL) + 2 * len(re.findall(r'[ñáéíóú¿¡]', (texto or '').lower()))
    en = sum(1 for w in palabras if w in INGLES)
    if es == en == 0:
        return None
    return 1.0 if es > en else 0.0


def cargar_lastfm(pistas):
    if not os.path.exists(LASTFM):
        return {}, {}
    c = read_json(LASTFM)
    art = {n(k): {n(a): m for a, m in v} for k, v in c.get('artistas', {}).items()}
    can = {}
    for k, v in c.get('canciones', {}).items():
        ar, ti = k.split('\x1f', 1)
        can[(n(ar), n(ti))] = {(n(a), n(t)): m for a, t, m in v}
    return art, can


def familia(g1, g2):
    if not g1 or not g2:
        return 0.0
    if g1 == g2:
        return 1.0
    return 0.5 if any(g1 in f and g2 in f for f in FAMILIAS) else 0.0


def acustica(a, b):
    if not a['z'] or not b['z']:
        return None
    pares = [(x, y) for x, y in zip(a['z'], b['z']) if x is not None and y is not None]
    if not pares:
        return None
    d = math.sqrt(sum((x - y) ** 2 for x, y in pares) / len(pares))
    return math.exp(-d)


def puntuar(s, c, lf_art, lf_can):
    partes = {}
    ac = acustica(s, c)
    partes['acustica'] = ac if ac is not None else 0.4
    sim_can = lf_can.get((s['pa'], s['nt']), {})
    partes['lf_cancion'] = sim_can.get((c['pa'], c['nt']), 0.0)
    if c['pa'] == s['pa']:
        partes['lf_artista'] = 0.8
    else:
        partes['lf_artista'] = lf_art.get(s['pa'], {}).get(c['pa'], 0.0)
    partes['genero'] = familia(s['genre'], c['genre'])
    if s['year'] and c['year']:
        partes['epoca'] = math.exp(-((s['year'] - c['year']) / 8) ** 2)
    else:
        partes['epoca'] = 0.5
    total = sum(PESOS[k] * v for k, v in partes.items())
    if c['ver'] != s['ver']:
        total -= 0.12  # no confundir en vivo / remix / acústica con la de estudio
    if c['skips'] > max(2, c['plays']):
        total -= 0.05
    if s['lang'] and c['lang'] and s['lang'] != c['lang']:
        total -= 0.10  # no cambiar de idioma a media lista
    return total, partes


def candidatas(seed, pistas, lf_art, lf_can, k):
    s = pistas[seed]
    puntos = []
    for cid, c in pistas.items():
        if cid == seed or (c['nt'] == s['nt'] and c['pa'] == s['pa']):
            continue  # ni la misma canción ni otra copia/versión idéntica
        total, _ = puntuar(s, c, lf_art, lf_can)
        puntos.append((total, cid))
    puntos.sort(reverse=True)
    # diversidad en la propia lista: como mucho 2 del mismo artista entre las candidatas (la semilla aparte)
    salida, por_artista = [], collections.Counter()
    for total, cid in puntos:
        if por_artista[pistas[cid]['pa']] >= (1 if pistas[cid]['pa'] == s['pa'] else 2):
            continue
        por_artista[pistas[cid]['pa']] += 1
        salida.append(cid)
        if len(salida) >= k:
            break
    return salida


def simular_firmware(seed, grafo, pistas, largo=25, rng=None):
    """Como el iPod: semilla primero; grupo = similares de la semilla + de cada elegida; espaciado artista ≥ 6
    y álbum ≥ 10, que se relaja si no alcanza; ~3/10 descartadas al azar al principio."""
    rng = rng or random.Random(seed)
    lista, grupo, vistos = [seed], list(grafo.get(seed, [])), {seed}
    dist_art, dist_alb, azar = 6, 10, True
    while len(lista) < largo:
        elegida = None
        for cid in grupo:
            if cid in vistos or cid not in pistas:
                continue
            ultimos = lista[-dist_art:]
            if any(pistas[x]['pa'] == pistas[cid]['pa'] for x in ultimos):
                continue
            if any(pistas[x]['alb'] == pistas[cid]['alb'] for x in lista[-dist_alb:]):
                continue
            if azar and rng.random() < 0.3:
                continue
            elegida = cid
            break
        if elegida is None:
            if dist_art <= 1 and dist_alb <= 1 and not azar:
                break
            azar = False
            dist_art, dist_alb = max(1, dist_art - 1), max(1, dist_alb - 1)
            continue
        lista.append(elegida)
        vistos.add(elegida)
        grupo.extend(x for x in grafo.get(elegida, []) if x not in vistos)
    return lista
