#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_datos.py; entradas y uso en README.md."""
import collections
import csv
import json
import math
import os
import random
import re
import sys

from genius_config import DATA_DIR
SALIDA = str(DATA_DIR / 'genius-datos.json')

# Sustain300e: regex limpias para vtipo (Paso A) — evitan falsos positivos en títulos y ediciones Deluxe/Album Version.
RX_VIVO = re.compile(
    r'(\(\s*(?:live|directo)\b|\[\s*(?:live|directo)\b|'
    r'\blive\s*(?:at|from|in|on|version|album|session|sessions|ep)\b|'
    r'\b(?:en vivo|ao vivo|en directo|desde el|unplugged|mtv unplugged|concierto|sesi[oó]n en vivo)\b|'
    r'-\s*live\b)',
    re.I,
)
RX_VIVO_ALBUM = re.compile(
    r'(\(\s*(?:live|directo)\b|\[\s*(?:live|directo)\b|\blive!|'
    r'\b(?:en vivo|ao vivo|en directo|unplugged|mtv unplugged|concierto|sesi[oó]n en vivo|'
    r'live at|live from|live in)\b)',
    re.I,
)
RX_REMIX = re.compile(
    r'\b(remix|remixed|rmx|remezcla|club mix|extended mix|radio edit|vip mix|bootleg|sped up|slowed|reverb)\b',
    re.I,
)
RX_REMIX_ALBUM = re.compile(r'(\(\s*remix\b|\[\s*remix\b)', re.I)
RX_ACUSTICA = re.compile(r'\b(ac[uú]stic[oa]|acoustics?|unplugged|piano version|versi[oó]n piano)\b', re.I)
RX_OTRA = re.compile(
    r'(\(\s*(?:instrumental|karaoke|demo|cover|tribute|tributo)\b|'
    r'\b(?:instrumental|karaoke|demo version|tribute to)\b)',
    re.I,
)
ARTISTAS_SIN_HERENCIA = {'', 'variousartists', 'variosartistas'}


def version_limpia(title, album):
    """Sustain300e: clasifica la versión real evitando falsos positivos de títulos y ediciones de estudio."""
    t = title or ''
    a = album or ''
    txt = f'{t} {a}'
    if RX_REMIX.search(t) or RX_REMIX_ALBUM.search(a):
        return 'remix'
    if RX_ACUSTICA.search(txt):
        if re.search(r'\b(mtv|unplugged|en vivo|live)\b', txt, re.I):
            return 'vivo'
        return 'acustica'
    if RX_VIVO.search(t) or RX_VIVO_ALBUM.search(a):
        return 'vivo'
    if RX_OTRA.search(t):
        return 'otra'
    return 'estudio'


def _items_tagv(tv):
    if not tv:
        return []
    return list(tv.items()) if isinstance(tv, dict) else list(tv)


def heredar_tagv_intra_artista(pistas_iter, como_lista=False):
    """Sustain300e: hereda el vector tagv L2-normalizado del mismo artista principal (pa) a pistas sin tagv."""
    pistas = list(pistas_iter)
    grupos = collections.defaultdict(list)
    for p in pistas:
        pa = (p.get('pa') or '').strip()
        items = _items_tagv(p.get('tagv'))
        if pa and pa not in ARTISTAS_SIN_HERENCIA and items:
            grupos[pa].append(items)

    heredados = {}
    for pa, lista_vecs in grupos.items():
        acc = collections.Counter()
        for items in lista_vecs:
            for tag, peso in items:
                acc[tag] += float(peso)
        n_vecs = len(lista_vecs)
        mean_vec = {tag: suma / n_vecs for tag, suma in acc.items()}
        norm = math.sqrt(sum(v * v for v in mean_vec.values()))
        if norm > 0.0:
            ordenado = [(tag, mean_vec[tag] / norm) for tag in sorted(mean_vec)]
            heredados[pa] = ordenado if como_lista else dict(ordenado)

    recuperadas = 0
    for p in pistas:
        pa = (p.get('pa') or '').strip()
        if not p.get('tagv') and pa in heredados:
            vec = heredados[pa]
            p['tagv'] = [list(par) for par in vec] if como_lista else dict(vec)
            recuperadas += 1
    return recuperadas


def recalcular_obras(pistas_dict):
    """Sustain300e: recalcula el identificador de obra tras limpiar vtipo (mismo criterio que genius_motor2)."""
    grupos = collections.defaultdict(list)
    for t in pistas_dict.values():
        grupos[(t['base'], t['vtipo'])].append(t)
    for lst in grupos.values():
        lst.sort(key=lambda t: t['id'])
        for i, t in enumerate(lst):
            t['obra'] = t['id']
            for u in lst[:i]:
                if u['arts'] & t['arts'] and abs((u['dur'] or 0) - (t['dur'] or 0)) <= 3:
                    t['obra'] = u['obra']
                    break


def _escribir_json_atomico(datos, salida):
    carpeta = os.path.dirname(os.path.abspath(salida))
    if carpeta:
        os.makedirs(carpeta, exist_ok=True)
    tmp = salida + '.tmp'
    with open(tmp, 'w', encoding='utf-8') as fh:
        json.dump(datos, fh, ensure_ascii=False)
    os.replace(tmp, salida)


def generar_desde_datos(ruta_datos, ruta_bib, salida, nombre_cfg='v2 final mejorado', sin_paso_a=False):
    """Sustain300e: aplica Paso A offline sobre un genius-datos.json y un biblioteca.csv de prueba."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import genius_motor2 as m2  # noqa: E402

    cfg = m2.resolver(nombre_cfg)
    with open(ruta_datos, encoding='utf-8') as fh:
        datos = json.load(fh)
    bib = {}
    with open(ruta_bib, encoding='utf-8') as fh:
        for row in csv.DictReader(fh):
            bib[int(row['id'])] = row

    pistas = datos['pistas']
    cambios_vtipo = 0
    con_skips = 0
    for p in pistas:
        b = bib.get(p['id'], {})
        if not sin_paso_a:
            nuevo_v = version_limpia(b.get('title', ''), b.get('album', ''))
            if p.get('vtipo') != nuevo_v:
                cambios_vtipo += 1
            p['vtipo'] = nuevo_v
        skips = int(b.get('skip_count') or 0)
        p['skips'] = skips
        if skips > 0:
            con_skips += 1

    recuperadas = 0 if sin_paso_a else heredar_tagv_intra_artista(pistas, como_lista=True)
    art_tags = {} if sin_paso_a else {}
    if sin_paso_a and datos.get('art_tags'):
        art_tags = datos['art_tags']
    else:
        for p in pistas:
            if len(p.get('arts') or []) == 1 and p.get('tagv'):
                a = p['arts'][0]
                if a not in art_tags:
                    art_tags[a] = p['tagv']
        art_tags = {a: art_tags[a] for a in sorted(art_tags)}

    datos['config'] = {'nombre': nombre_cfg, **{k: v for k, v in cfg.items() if k != 'base'}}
    datos['art_tags'] = art_tags
    _escribir_json_atomico(datos, salida)
    print(
        f'datos Genius ({nombre_cfg}, Paso A={"no" if sin_paso_a else "sí"} offline): {len(pistas)} pistas, '
        f'+{recuperadas} tagv heredados, {cambios_vtipo} vtipo corregidos, '
        f'{con_skips} con skips>0 → {salida}'
    )


def main():
    a = sys.argv[1:]
    arg = lambda k, d=None: a[a.index(k) + 1] if k in a else d  # noqa: E731
    salida = os.path.expanduser(arg('--salida', SALIDA))
    nombre_cfg = arg('--config', 'v2 final mejorado')
    sin_paso_a = '--sin-paso-a' in a

    if '--desde-datos' in a:
        ruta_datos = os.path.expanduser(arg('--desde-datos'))
        ruta_bib = os.path.expanduser(arg('--bib'))
        if not ruta_datos or not ruta_bib:
            raise SystemExit('uso: genius_datos.py --desde-datos RUTA_JSON --bib RUTA_CSV --salida RUTA_SALIDA')
        generar_desde_datos(ruta_datos, ruta_bib, salida, nombre_cfg=nombre_cfg, sin_paso_a=sin_paso_a)
        return

    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import genius_motor2 as m2  # noqa: E402
    import genius_motor_v1 as v1  # noqa: E402

    n_ref = int(arg('--referencias', 0))
    cfg = m2.resolver(nombre_cfg)
    motor = m2.MotorV21(paso_a=not sin_paso_a)
    cambios_vtipo, recuperadas = motor.paso_a_stats

    pistas = []
    art_necesarios = set()
    for tid in sorted(motor.p):
        t = motor.p[tid]
        art_necesarios.update(t['arts'])
        sim_can = motor.lf_can.get((t['pa'], t['nt'])) or {}
        pistas.append({
            'id': tid,
            'arts': sorted(t['arts']),
            'nt': t['nt'], 'pa': t['pa'], 'n_artist': v1.n(t['artist']),
            'alb': t['alb'], 'obra': t['obra'], 'vtipo': t['vtipo'], 'idioma': t['idioma'],
            'genre': t['genre'], 'year': t['year'], 'plays': t['plays'],
            'skips': int(t.get('skips') or 0),
            'z': t['z'],
            'tagv': list(t['tagv'].items()) if t['tagv'] else None,
            'simart': t['simart'],
            'lf_can': {f'{pa}\x1f{nt}': m for (pa, nt), m in sim_can.items()},
        })
    art_tags = {a: list(motor.tags[a].items()) for a in sorted(art_necesarios) if motor.tags.get(a)}
    datos = {
        'version': 1,
        'config': {'nombre': nombre_cfg, **{k: v for k, v in cfg.items() if k != 'base'}},
        'familias': [sorted(f) for f in v1.FAMILIAS],
        'art_tags': art_tags,
        'pistas': pistas,
    }
    if n_ref:
        rng = random.Random(4242)
        semillas = rng.sample(sorted(motor.p), n_ref)
        datos['referencias'] = [{'semilla': s, 'candidatas': motor.candidatas(s, cfg), 'lista': motor.lista(s, cfg)}
                                for s in semillas]
    _escribir_json_atomico(datos, salida)
    print(
        f'datos Genius ({nombre_cfg}, Paso A={"no" if sin_paso_a else "sí"}): {len(pistas)} pistas '
        f'(+{recuperadas} tagv heredados, {cambios_vtipo} vtipo corregidos), {n_ref} referencias → {salida}'
    )


if __name__ == '__main__':
    main()
