#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_motor2.py; entradas y uso en README.md."""
import collections
import json
import math
import os
import random
import re
import statistics
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import genius_motor_v1 as v1  # noqa: E402
from genius_config import read_json

LASTFM = v1.LASTFM

GENERICOS = {'seen live', 'favorites', 'favourite', 'favorite', 'love', 'awesome', 'beautiful', 'male vocalists',
             'female vocalists', 'male vocalist', 'female vocalist', 'my music', 'albums i own', 'spotify', 'cool',
             'good', 'amazing', 'best', 'all', 'music', 'under 2000 listeners', 'singer-songwriter-ish', 'sexy'}
IDIOMA_TAGS = {'spanish': 'es', 'espanol': 'es', 'español': 'es', 'en espanol': 'es', 'rock en espanol': 'es',
               'rock en español': 'es', 'latin': None, 'english': 'en', 'british': 'en', 'american': 'en',
               'uk': 'en', 'usa': 'en', 'portuguese': 'pt', 'brazilian': 'pt', 'french': 'fr', 'italian': 'it',
               'german': 'de', 'japanese': 'ja', 'k-pop': 'ko', 'korean': 'ko'}
VERSION = [
    ('vivo', re.compile(r'\b(en vivo|live\b|ao vivo|en directo|directo\b|desde el|unplugged|mtv|concierto|'
                        r'tour\b|sesi[oó]n en vivo|live at|live from|live in)', re.I)),
    ('remix', re.compile(r'\b(remix|rmx|remezcla|club mix|extended mix|radio edit|edit\b|vip mix|bootleg|'
                         r'sped up|slowed|reverb)', re.I)),
    ('acustica', re.compile(r'\b(ac[uú]stic[oa]|acoustic|unplugged|piano version|versi[oó]n piano)', re.I)),
    ('otra', re.compile(r'\b(instrumental|karaoke|demo|versi[oó]n|version|cover|tribute|tributo)\b', re.I)),
]
SEP = re.compile(r'\s*(?:,|&|/|\+|\bfeat\.?\b|\bft\.?\b|\bfeaturing\b|\bcon\b|\bx\b|\bvs\.?\b|\band\b)\s*', re.I)
ALIAS = {'pxndx': 'panda'}


def norm_artista(a):
    a = v1.sin_acento(a)
    a = re.sub(r'\s+y su[s]?\s.*$', '', a)          # "Julion Alvarez Y Su Norteño Banda"
    a = re.sub(r'^(the|los|las|la|el)\s+', '', a)
    a = re.sub(r'[^a-z0-9 ]', '', a).strip()
    a = re.sub(r'\s+', ' ', a)
    return ALIAS.get(a.replace(' ', ''), a.replace(' ', ''))


def artistas_de(p):
    partes = [x for x in SEP.split(p['artist'] or '') if x and x.strip()]
    out = {norm_artista(x) for x in partes if norm_artista(x)}
    if p.get('album_artist') and 'various' not in p['album_artist'].lower():
        out.add(norm_artista(SEP.split(p['album_artist'])[0]))
    return out or {norm_artista(p['artist'] or '?')}


def titulo_base(t):
    t = re.sub(r'\((?:feat|ft|with|con)[^)]*\)|\[(?:feat|ft|with|con)[^]]*\]', '', t or '', flags=re.I)
    t = re.split(r'\s(?:feat\.?|ft\.?)\s', t, flags=re.I)[0]
    t = re.sub(r'\((?:remaster(?:ed|izado)?[^)]*|\d{4} remaster[^)]*|album version|single version)\)', '', t,
               flags=re.I)
    return v1.n(t)


def version_de(p):
    texto = f"{p['title']} {p['album'] or ''}"
    for nombre, rx in VERSION:
        if rx.search(texto):
            return nombre
    return 'estudio'


def cargar_tags(pistas):
    if not os.path.exists(LASTFM):
        return {}, {}
    c = read_json(LASTFM)
    crudos = {norm_artista(k): [(t, n) for t, n in v if t not in GENERICOS and n > 0]
              for k, v in c.get('tags_artista', {}).items()}
    # IDF sobre los artistas de la biblioteca
    df = collections.Counter(t for v in crudos.values() for t, _ in v)
    total = max(1, len(crudos))
    vect, idioma = {}, {}
    for a, v in crudos.items():
        w = {t: (n / 100) * math.log(1 + total / (1 + df[t])) for t, n in v}
        nrm = math.sqrt(sum(x * x for x in w.values())) or 1
        vect[a] = {t: x / nrm for t, x in w.items()}
        votos = collections.Counter()
        for t, n in v:
            if IDIOMA_TAGS.get(t):
                votos[IDIOMA_TAGS[t]] += n
        if votos:
            idioma[a] = votos.most_common(1)[0][0]
    return vect, idioma


def coseno(a, b):
    if not a or not b:
        return None
    if len(a) > len(b):
        a, b = b, a
    return sum(x * b.get(t, 0) for t, x in a.items())


CONFIGS = {
    'v1 (base)': None,
    'v2': {'pesos': {'acustica': .22, 'lf_cancion': .25, 'lf_artista': .18, 'escena': .25, 'genero': .05,
                     'epoca': .05}, 'dinamico': True, 'k': 32, 'tope': 2, 'compat': 0.06, 'idioma': 'estricto10'},
    # Elegida en la segunda ronda (27 nov): v2 con el idioma como castigo en toda la lista.
    'v2 elegida': {'base': 'v2', 'idioma': 'castigo'},
    # Tercera ronda (27 nov): mismos pesos que "v2 elegida" + misma obra = una, colaboraciones compatibles con
    # todos sus artistas, artistas sin tags solo con relación directa o mismo género y sonido parecido.
    'v2 refinada': {'base': 'v2', 'idioma': 'castigo', 'refina': True},
    'v2 refinada + continuidad': {'base': 'v2', 'idioma': 'castigo', 'refina': True, 'continuidad': True},
    'v2 + misma obra': {'base': 'v2', 'idioma': 'castigo', 'obra': True},
    'v2 + colaboraciones': {'base': 'v2', 'idioma': 'castigo', 'obra': True, 'colab': True},
    'v2 + sin tags': {'base': 'v2', 'idioma': 'castigo', 'obra': True, 'sintags': True},
    # Final (27 nov): v2 elegida + misma obra + colaboraciones (solo la relación de la propia canción salva a una
    # colaboración de otra escena) + versiones asimétricas (de estudio no se pasa a vivo/remix; de vivo sí a estudio).
    'v2 final': {'base': 'v2', 'idioma': 'castigo', 'obra': True, 'colab': True, 'colab_estricta': True,
                 'version_asim': True},
    'v2 sin pesos dinámicos': {'pesos': {'acustica': .22, 'lf_cancion': .25, 'lf_artista': .18, 'escena': .25,
                                         'genero': .05, 'epoca': .05}, 'dinamico': False, 'k': 32, 'tope': 2,
                               'compat': 0.06, 'idioma': 'estricto10'},
    'v2 k=64': {'base': 'v2', 'k': 64},
    'v2 k=128': {'base': 'v2', 'k': 128},
    'v2 tope 3': {'base': 'v2', 'tope': 3},
    'v2 sin filtro de compatibilidad': {'base': 'v2', 'compat': 0.0},
    'v2 idioma solo castigo': {'base': 'v2', 'idioma': 'castigo'},
}


def resolver(nombre):
    c = CONFIGS[nombre]
    if c and 'base' in c:
        base = dict(CONFIGS[c['base']])
        base.update({k: v for k, v in c.items() if k != 'base'})
        return base
    return c


class Motor:
    def __init__(self):
        self.p = v1.cargar()
        self.lf_art, self.lf_can = v1.cargar_lastfm(self.p)
        self.tags, self.idioma_tags = cargar_tags(self.p)
        for t in self.p.values():
            t['arts'] = artistas_de(t)
            t['na'] = norm_artista(v1.principal(t['artist']))
            t['vtipo'] = version_de(t)
            t['idioma'] = self.idioma_tags.get(t['na']) or t['lang']
            t['tagv'] = self.tags.get(t['na'])
            t['base'] = titulo_base(t['title'])
        # Misma obra: mismo título base, un artista en común, misma clase de versión y ±3 s.
        grupos = collections.defaultdict(list)
        for t in self.p.values():
            grupos[(t['base'], t['vtipo'])].append(t)
        for lst in grupos.values():
            lst.sort(key=lambda t: t['id'])
            for i, t in enumerate(lst):
                t['obra'] = t['id']
                for u in lst[:i]:
                    if u['arts'] & t['arts'] and abs((u['dur'] or 0) - (t['dur'] or 0)) <= 3:
                        t['obra'] = u['obra']
                        break

    def escena_colaboracion(self, s, c):
        """La escena de una canción con varios artistas: la del colaborador menos compatible con la semilla."""
        semillas = [self.tags[a] for a in s["arts"] if self.tags.get(a)] or ([s['tagv']] if s['tagv'] else [])
        suyos = [self.tags[a] for a in c["arts"] if self.tags.get(a)]
        if not semillas or not suyos:
            return None
        return min(max((coseno(x, y) or 0.0) for x in semillas) for y in suyos)

    def senales(self, s, c):
        sen = {}
        ac = v1.acustica(s, c)
        if ac is not None:
            sen['acustica'] = ac
        sim = self.lf_can.get((s['pa'], s['nt']))
        if sim:  # la semilla tiene datos de Last.fm: un 0 sí significa "no relacionada"
            sen['lf_cancion'] = sim.get((c['pa'], c['nt']), 0.0)
        art = self.lf_art.get(s['pa'])
        if s['arts'] & c['arts']:
            sen['lf_artista'] = 0.8
        elif art:
            sen['lf_artista'] = max([art.get(x, 0.0) for x in [c['pa']]] + [0.0])
        esc = coseno(s['tagv'], c['tagv'])
        if esc is not None:
            sen['escena'] = esc
        if s['genre'] and c['genre']:
            sen['genero'] = v1.familia(s['genre'], c['genre'])
        if s['year'] and c['year']:
            sen['epoca'] = math.exp(-((s['year'] - c['year']) / 8) ** 2)
        return sen

    def puntuar(self, s, c, cfg):
        sen = self.senales(s, c)
        pesos = cfg['pesos']
        if cfg['dinamico']:
            disp = {k: w for k, w in pesos.items() if k in sen and w > 0}
            tot = sum(disp.values()) or 1
            total = sum(w * sen[k] for k, w in disp.items()) / tot
        else:
            total = sum(w * sen.get(k, 0.4 if k == 'acustica' else 0.0) for k, w in pesos.items())
        if cfg.get('version_asim'):
            if c['vtipo'] != 'estudio' and c['vtipo'] != s['vtipo']:
                total -= 0.15  # de estudio (u otra) a vivo/remix/acústica: no
        elif c['vtipo'] != s['vtipo']:
            total -= 0.15
        if s['idioma'] and c['idioma'] and s['idioma'] != c['idioma'] and cfg['idioma'] == 'castigo':
            total -= 0.10
        # Sustain300e: penalización moderada a canciones muy saltadas (skips > plays y skips >= 2).
        castigo_skips = float(cfg.get('castigo_skips') or 0.0)
        if castigo_skips > 0.0 and c.get('skips', 0) > c.get('plays', 0) and c.get('skips', 0) >= 2:
            total -= castigo_skips
        return total, sen

    def compatible(self, s, c, sen, cfg):
        directa = sen.get('lf_cancion', 0) > 0 or sen.get('lf_artista', 0) > 0.05
        if cfg['compat'] and 'escena' in sen and sen['escena'] < cfg['compat'] and not directa:
            return False
        return True

    def puntajes(self, seed, cfg):
        """Todas las candidatas de `seed` ordenadas, con su compatibilidad; se guardan por (pesos, semilla)
        para que las configuraciones que solo cambian k, tope, filtro o idioma no recalculen."""
        clave = (json.dumps(cfg['pesos'], sort_keys=True), cfg['dinamico'], cfg['idioma'], cfg.get('refina'),
                 cfg.get('continuidad'), cfg.get('obra'), cfg.get('colab'), cfg.get('sintags'),
                 cfg.get('colab_estricta'), cfg.get('version_asim'), cfg.get('castigo_skips'), seed)
        memo = self.__dict__.setdefault('_memo', {})
        if clave not in memo:
            s = self.p[seed]
            puntos = []
            for cid, c in self.p.items():
                if cid == seed or (c['nt'] == s['nt'] and s['arts'] & c['arts']):
                    continue
                obra_on = cfg.get('refina') or cfg.get('obra')
                colab_on = cfg.get('refina') or cfg.get('colab')
                sintags_on = cfg.get('refina') or cfg.get('sintags')
                if obra_on and c['obra'] == s['obra']:
                    continue  # la misma grabación con otra etiqueta
                total, sen = self.puntuar(s, c, cfg)
                directa = sen.get('lf_cancion', 0) > 0 or sen.get('lf_artista', 0) > 0.05
                esc = sen.get('escena')
                if colab_on or sintags_on:
                    if colab_on and len(c['arts']) > 1:
                        colab = self.escena_colaboracion(s, c)
                        if colab is not None:
                            esc = colab if esc is None else min(esc, colab)
                            if cfg.get('colab_estricta') and colab < cfg['compat'] and not sen.get('lf_cancion', 0):
                                continue  # colaboración con un artista de otra escena y sin relación propia
                    if sintags_on and esc is None and not directa:
                        # artista sin tags: solo si comparte género y suena parecido
                        if not (sen.get('genero', 0) > 0 and sen.get('acustica', 0) >= 0.45):
                            continue
                if cfg.get('continuidad') and 'acustica' in sen:
                    total += 0.06 * (sen['acustica'] - 0.5) + 0.04 * (sen.get('epoca', 0.5) - 0.5)
                puntos.append((total, cid, esc, directa))
            puntos.sort(reverse=True)
            memo[clave] = puntos
        return memo[clave]

    def candidatas(self, seed, cfg, reserva=False):
        s = self.p[seed]
        puntos = [(t, cid, esc) for t, cid, esc, directa in self.puntajes(seed, cfg)
                  if not (cfg['compat'] and esc is not None and esc < cfg['compat'] and not directa)]
        obra_on = cfg.get('refina') or cfg.get('obra')
        salida, cuenta, obras = [], collections.Counter(), {s['obra']} if obra_on else set()
        for total, cid, esc in puntos:
            arts = self.p[cid]['arts']
            if obra_on:
                if self.p[cid]['obra'] in obras:
                    continue
                obras.add(self.p[cid]['obra'])
            # Sustain300e: ampliar el cupo propio solo con género conocido de la misma familia.
            misma_familia = v1.familia(s.get('genre'), self.p[cid].get('genre')) > 0
            escena_ok = not (cfg['compat'] and esc is not None and esc < cfg['compat'])
            propio = cfg.get('tope_propio', 5) if misma_familia and escena_ok else 1
            if not reserva and any(cuenta[a] >= (propio if a in s['arts'] else cfg['tope']) for a in arts):
                continue
            cuenta.update(arts)
            salida.append(cid)
            if len(salida) >= cfg['k']:
                break
        return salida

    def afines_reserva(self, seed, cfg):
        """Sustain300e: evidencia conservadora para aparatos con biblioteca parcial.

        No altera el ranking v2.1. Sin género o escena conocidos no se certifica
        afinidad; ni Last.fm ni el artista propio permiten saltarse estas reglas.
        """
        s = self.p[seed]
        return {cid for total, cid, esc, _ in self.puntajes(seed, cfg)
                if total >= 0.45 and esc is not None and esc >= max(0.06, cfg['compat'])
                and v1.familia(s.get('genre'), self.p[cid].get('genre')) > 0}

    def cupos_reserva(self, seed, cfg):
        """Sustain300e: todos los participantes y el cupo exacto por pareja."""
        s = self.p[seed]
        salida = {}
        for _, cid, esc, _ in self.puntajes(seed, cfg):
            misma_familia = v1.familia(s.get('genre'), self.p[cid].get('genre')) > 0
            escena_ok = not (cfg['compat'] and esc is not None and esc < cfg['compat'])
            propio = cfg.get('tope_propio', 5) if misma_familia and escena_ok else 1
            salida[cid] = {a: propio if a in s['arts'] else cfg['tope']
                           for a in self.p[cid]['arts']}
        return salida

    def lista(self, seed, cfg, largo=25):
        grafo = {seed: self.candidatas(seed, cfg)}
        for x in grafo[seed]:
            grafo[x] = self.candidatas(x, cfg)
        s = self.p[seed]
        pistas = self.p
        if cfg['idioma'] == 'estricto10' and s['idioma']:
            # las primeras 10 del mismo idioma (o sin idioma conocido)
            filtrado = {k: ([x for x in v if not pistas[x]['idioma'] or pistas[x]['idioma'] == s['idioma']]
                            if True else v) for k, v in grafo.items()}
            lst = simular(seed, filtrado, pistas, 10)
            resto = simular_desde(lst, grafo, pistas, largo)
            return resto
        return simular(seed, grafo, pistas, largo)


def simular(seed, grafo, pistas, largo):
    return simular_desde([seed], grafo, pistas, largo)


def simular_desde(inicio, grafo, pistas, largo):
    rng = random.Random(inicio[0])
    lista = list(inicio)
    vistos = set(lista)
    grupo = [x for i in lista for x in grafo.get(i, []) if x not in vistos]
    obras_ini = {pistas[i].get('obra') for i in lista}
    vistos.update(x for x in grupo if pistas[x].get('obra') in obras_ini and pistas[x].get('obra') is not None)
    dist_art, dist_alb, azar = 6, 10, True
    while len(lista) < largo:
        elegida = None
        for cid in grupo:
            if cid in vistos or cid not in pistas:
                continue
            if any(pistas[x]['arts'] & pistas[cid]['arts'] for x in lista[-dist_art:]):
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
        # la misma obra (otra copia de la misma grabación) no vuelve a salir
        vistos.update(x for x in grupo if pistas[x].get('obra') == pistas[elegida].get('obra'))
        grupo.extend(x for x in grafo.get(elegida, []) if x not in vistos)
    return lista



FAMILIA_TAG = [
    ('rock', ('metal', 'hard rock', 'heavy', 'punk', 'grunge', 'rock')),
    ('urbano', ('hip hop', 'hip-hop', 'rap', 'trap', 'reggaeton', 'reggaetón', 'urbano', 'dembow', 'perreo')),
    ('regional', ('norteno', 'norteño', 'banda', 'corridos', 'regional mexicano', 'grupero', 'mariachi',
                  'ranchera', 'sierreño', 'cumbia')),
    ('electronica', ('electronic', 'house', 'techno', 'edm', 'dance', 'trance', 'electro')),
    ('soul', ('soul', 'r&b', 'rnb', 'funk', 'motown', 'disco')),
    ('folk', ('folk', 'acoustic', 'singer-songwriter', 'cantautor')),
    ('pop', ('pop',)),
    ('ska', ('ska', 'reggae')),
    ('jazz', ('jazz', 'blues')),
]
FAMILIA_GENERO = {
    'rock': 'rock', 'rock en espanol': 'rock', 'metal': 'rock', 'alternativo': None, 'hip hop y rap': 'urbano',
    'urbano latino': 'urbano', 'regional mexicano': 'regional', 'electronica y dance': None, 'r&b y soul': 'soul',
    'folk y cantautores': 'folk', 'pop': 'pop', 'pop latino': 'pop', 'reggae y ska': 'ska', 'jazz': 'jazz',
}


def familia_de_tags(tags):
    votos = collections.Counter()
    for t, n in tags:
        for fam, claves in FAMILIA_TAG:
            if any(k in t for k in claves):
                votos[fam] += n
                break
    return votos.most_common(1)[0][0] if votos else None


class MotorV21(Motor):
    """Identidad verificada: el nombre completo primero, tags por canción, verificación del artista contra sus
    canciones y contra el género de la biblioteca, escena heredada para artistas sin tags."""

    def __init__(self, paso_a=True):
        super().__init__()
        c = read_json(LASTFM) if os.path.exists(LASTFM) else {}
        completo = c.get('artista_completo', {})
        por_cancion = c.get('tags_cancion', {})
        viejo_tags = c.get('tags_artista', {})
        viejo_sim = c.get('artistas', {})
        df = collections.Counter(t for v in viejo_tags.values() for t, _ in v if t not in GENERICOS)
        total = max(1, len(viejo_tags))

        def vect(tags):
            w = {t: (n / 100) * math.log(1 + total / (1 + df[t])) for t, n in tags if t not in GENERICOS and n > 0}
            nrm = math.sqrt(sum(x * x for x in w.values())) or 1
            return {t: x / nrm for t, x in w.items()} if w else None

        def media(vs):
            vs = [v for v in vs if v]
            if not vs:
                return None
            acc = collections.Counter()
            for v in vs:
                acc.update(v)
            nrm = math.sqrt(sum(x * x for x in acc.values())) or 1
            return {t: x / nrm for t, x in acc.items()}

        por_artista = collections.defaultdict(list)
        for t in self.p.values():
            por_artista[t['artist']].append(t)
        self.diag = {}
        art_vec, art_sim, art_lang = {}, {}, {}
        for nombre, pistas in por_artista.items():
            full = completo.get(nombre) or {}
            tags_art = full.get('tags') or []
            similares = full.get('similares') or []
            fuente = 'completo'
            if not tags_art:  # Last.fm no conoce el nombre completo: el artista principal
                principal = v1.principal(nombre)
                tags_art = viejo_tags.get(principal) or []
                similares = viejo_sim.get(principal) or []
                fuente = 'principal' if principal != nombre else 'completo'
            vec_art = vect(tags_art)
            vec_canc = media(vect(por_cancion.get(nombre + '\x1f' + t['title']) or []) for t in pistas)
            generos = collections.Counter(FAMILIA_GENERO.get(t['genre']) for t in pistas if t['genre'])
            gen_fam = next((g for g, _ in generos.most_common() if g), None)
            estado = 'sin datos'
            if vec_art and vec_canc:
                if (coseno(vec_art, vec_canc) or 0) >= 0.15:
                    estado = 'verificado'
                else:
                    estado = 'otro artista (se usan los tags de sus canciones)'
                    vec_art, similares = vec_canc, []
            elif vec_art:
                fam_tags = familia_de_tags(tags_art)
                if gen_fam and fam_tags and gen_fam != fam_tags:
                    estado = 'descartado: Last.fm dice ' + fam_tags + ', la biblioteca ' + gen_fam
                    vec_art, similares, tags_art = None, [], []
                elif fuente == 'principal':
                    estado = 'principal sin verificar'
                else:
                    estado = 'nombre exacto'
            elif vec_canc:
                vec_art, estado = vec_canc, 'solo tags de canciones'
            art_vec[nombre] = vec_art
            art_sim[nombre] = {v1.n(a): m for a, m in similares}
            votos = collections.Counter()
            for t, n in tags_art:
                if IDIOMA_TAGS.get(t):
                    votos[IDIOMA_TAGS[t]] += n
            art_lang[nombre] = votos.most_common(1)[0][0] if votos else None
            self.diag[nombre] = {'fuente': fuente, 'estado': estado,
                                 'tags': [t for t, _ in tags_art[:6]], 'similares': [a for a, _ in similares[:5]]}
        # herencia: artistas sin escena toman la media de sus similares con escena
        nombre_de = {v1.n(a): a for a in por_artista}
        for nombre in por_artista:
            if not art_vec.get(nombre):
                herencia = media(art_vec.get(nombre_de.get(s)) for s in list(art_sim[nombre])[:8])
                if herencia:
                    art_vec[nombre] = herencia
                    self.diag[nombre]['estado'] += ' → escena heredada de sus similares'
        for t in self.p.values():
            vc = vect(por_cancion.get(t['artist'] + '\x1f' + t['title']) or [])
            t['tagv'] = vc if (vc and len(vc) >= 2) else art_vec.get(t['artist'])
            t['simart'] = art_sim.get(t['artist'], {})
            t['idioma'] = art_lang.get(t['artist']) or t['lang']
        # Sustain300e: Paso A opcional (limpieza de vtipo, recálculo de obras y herencia intra-artista de tagv).
        cambios_vtipo, recuperadas = 0, 0
        if paso_a:
            from genius_datos import heredar_tagv_intra_artista, recalcular_obras, version_limpia

            for t in self.p.values():
                nuevo_v = version_limpia(t.get('title', ''), t.get('album', ''))
                if t['vtipo'] != nuevo_v:
                    cambios_vtipo += 1
                    t['vtipo'] = nuevo_v
            if cambios_vtipo:
                recalcular_obras(self.p)
            recuperadas = heredar_tagv_intra_artista(self.p.values(), como_lista=False)
        self.paso_a_stats = (cambios_vtipo, recuperadas)
        # Sustain300e: alinear self.tags (usado en escena_colaboracion) con las escenas verificadas/limpias.
        solistas = collections.defaultdict(list)
        for t in self.p.values():
            if len(t['arts']) == 1:
                solistas[next(iter(t['arts']))].append(t.get('tagv'))
        for a, vecs in solistas.items():
            valido = next((v for v in vecs if v), None)
            if valido is not None:
                self.tags[a] = valido
            else:
                self.tags.pop(a, None)

    def senales(self, s, c):
        sen = Motor.senales(self, s, c)
        # artistas similares: los del artista verificado (no los del nombre partido)
        if s['arts'] & c['arts']:
            sen['lf_artista'] = 0.8
        elif s['simart']:
            sen['lf_artista'] = max(s['simart'].get(v1.n(c['artist']), 0.0), s['simart'].get(c['pa'], 0.0))
        else:
            sen.pop('lf_artista', None)
        return sen


CONFIGS['v2.1'] = {'base': 'v2', 'idioma': 'castigo', 'obra': True, 'version_asim': True}
# Sustain300e: motor por omisión (configuración aprobada) — v2 final + Paso A + penalización de saltos.
CONFIGS['v2 final mejorado'] = {
    'tope_propio': 5,
    'base': 'v2',
    'idioma': 'castigo',
    'obra': True,
    'colab': True,
    'colab_estricta': True,
    'version_asim': True,
    'castigo_skips': 0.08,
}
