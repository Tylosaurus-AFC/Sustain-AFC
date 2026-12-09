#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain-AFC: genius_exportar.py; entradas y uso en README.md."""
import os
import sqlite3
import struct
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import genius_motor2 as m2  # noqa: E402

from genius_config import DATA_DIR
SALIDA = str(DATA_DIR / 'genius-sustain')
MIGRACION = str(DATA_DIR / 'genius')
ESQUEMA = [
    'CREATE TABLE genius_metadata (genius_id INTEGER NOT NULL, version INTEGER, data BLOB, PRIMARY KEY (genius_id))',
    'CREATE TABLE genius_similarities (genius_id INTEGER NOT NULL, version INTEGER, data BLOB, '
    'PRIMARY KEY (genius_id))',
    'CREATE TABLE genius_config (id INTEGER NOT NULL, version INTEGER, default_num_results INTEGER DEFAULT 0, '
    'min_num_results INTEGER DEFAULT 0, data BLOB, PRIMARY KEY (id), UNIQUE (version))',
]
COLA = struct.pack('<11I', 70, 100, 1, 20, 50, 10, 10, 0, 0, 10, 20)


def config_blob():
    reglas = [(3, 1, 1, 6, 2), (3, 2, 1, 10, 2)]  # (opcode, campo, piso, distancia, azar): artista, álbum
    return struct.pack('<I', len(reglas)) + b''.join(struct.pack('<5I', *r) for r in reglas) + COLA


def similitudes_blob(ids):
    cuerpo = struct.pack('<I', len(ids)) + b''.join(struct.pack('<Q', g) for g in ids)
    return struct.pack('<II', 0, len(cuerpo)) + cuerpo


def metadatos_blob(artista, album, gid):
    return struct.pack('<4Q', 1, artista, album, gid)


def esperar_si_pausado():
    """Sustain300e: coopera con la pausa en segundo plano cuando la CPU o el iPod están ocupados."""
    pausa = os.environ.get('GENIUS_PAUSA_ARCHIVO')
    if not pausa:
        return
    espera = float(os.environ.get('GENIUS_PAUSA_ESPERA', '1.0'))
    while os.path.exists(pausa):
        time.sleep(espera)


def crear_motor(nombre, modo_motor='auto'):
    """Sustain300e: selecciona el motor según la configuración o el parámetro --motor."""
    if modo_motor == 'paso-a':
        return m2.MotorV21(paso_a=True)
    if modo_motor == 'v21':
        return m2.MotorV21(paso_a=False)
    if modo_motor == 'anterior':
        return m2.Motor()
    if nombre == 'v2 final mejorado':
        return m2.MotorV21(paso_a=True)
    if nombre == 'v2.1':
        return m2.MotorV21(paso_a=False)
    return m2.Motor()


def main():
    a = sys.argv[1:]
    arg = lambda k, d=None: a[a.index(k) + 1] if k in a else d  # noqa: E731
    nombre = arg('--config', 'v2 final mejorado')
    modo_motor = arg('--motor', 'auto')
    salida = os.path.expanduser(arg('--salida', SALIDA))
    maximo = int(arg('--maximo', 10**9))
    cfg = m2.resolver(nombre)
    motor = crear_motor(nombre, modo_motor)
    pistas = motor.p
    # Sustain300e: diferir los cupos al aparato, conservando los demás criterios.
    cfg = dict(cfg, k=len(pistas), tope_propio=int(arg('--tope-propio', cfg.get('tope_propio', 5))))
    # ids: conservar los de la migración (iTunes), luego los de la exportación anterior; nuevos para el resto
    def leer_ids(carpeta):
        ruta = os.path.join(carpeta, 'ids.tsv')
        if not os.path.exists(ruta):
            return {}
        return {int(t): int(g) for t, g in (linea.split('\t') for linea in open(ruta) if '\t' in linea)}
    previos = leer_ids(MIGRACION)
    anteriores = leer_ids(os.path.expanduser(arg('--previos', SALIDA)))
    reservados = set(previos.values()) | set(anteriores.values())
    usados = set()
    gid_de = {}
    siguiente = 900_000_000
    for tid in sorted(pistas):
        if tid in previos and previos[tid] not in usados:  # un id de iTunes, una sola pista
            gid_de[tid] = previos[tid]
            usados.add(previos[tid])
        elif tid in anteriores and anteriores[tid] not in usados:  # el de la exportación anterior
            gid_de[tid] = anteriores[tid]
            usados.add(anteriores[tid])
        else:
            while siguiente in usados or siguiente in reservados:
                siguiente += 1
            gid_de[tid] = siguiente
            usados.add(siguiente)
            siguiente += 1
    # claves de artista y álbum (un espacio propio de claves)
    claves_art, claves_alb = {}, {}
    inicio = time.time()
    os.makedirs(salida, exist_ok=True)
    tmpdir = tempfile.mkdtemp(dir=salida, prefix='.exportando-')
    ruta = os.path.join(tmpdir, 'Extras.itdb')
    con = sqlite3.connect(ruta)
    for sql in ESQUEMA:
        con.execute(sql)
    # Sustain300e: transporte interno; la poda elimina esta tabla antes de escribir el iPod.
    con.execute('CREATE TABLE sustain_cupos (semilla INTEGER, candidata INTEGER, artista TEXT, tope INTEGER)')
    con.execute('CREATE TABLE sustain_afines (semilla INTEGER, candidata INTEGER, PRIMARY KEY (semilla, candidata))')
    con.execute('PRAGMA user_version = 2')
    con.execute('INSERT INTO genius_config VALUES (1, 2, 25, 10, ?)', (config_blob(),))
    hechas = 0
    for tid in sorted(pistas):
        if hechas >= maximo:
            break
        p = pistas[tid]
        cands = motor.candidatas(tid, cfg, reserva=True)
        cupos = motor.cupos_reserva(tid, cfg)
        afines = motor.afines_reserva(tid, cfg)
        con.executemany('INSERT INTO sustain_afines VALUES (?, ?)',
                        [(gid_de[tid], gid_de[c]) for c in cands if c in afines])
        con.executemany('INSERT INTO sustain_cupos VALUES (?, ?, ?, ?)',
                        [(gid_de[tid], gid_de[c], a, tope)
                         for c in cands for a, tope in cupos[c].items()])
        art = claves_art.setdefault(p['na'], len(claves_art) + 1)
        alb = claves_alb.setdefault(p['alb'], len(claves_alb) + 1)
        con.execute('INSERT INTO genius_metadata VALUES (?, 1, ?)', (gid_de[tid], metadatos_blob(art, alb, gid_de[tid])))
        con.execute('INSERT INTO genius_similarities VALUES (?, 1, ?)',
                    (gid_de[tid], similitudes_blob([gid_de[c] for c in cands])))
        hechas += 1
        if hechas % 50 == 0:
            esperar_si_pausado()
        if hechas % 250 == 0:
            con.commit()
            print(f'{hechas}/{len(pistas)} ({time.time() - inicio:.0f} s)', flush=True)
    esperar_si_pausado()
    con.commit()
    con.execute('VACUUM')
    con.close()
    with open(os.path.join(tmpdir, 'ids.tsv'), 'w') as fh:
        for tid in sorted(pistas)[:hechas]:
            fh.write(f'{tid}\t{gid_de[tid]}\n')
    cuid = open(os.path.join(MIGRACION, 'cuid.txt')).read() if os.path.exists(os.path.join(MIGRACION, 'cuid.txt')) \
        else '0' * 32 + '\n'
    open(os.path.join(tmpdir, 'cuid.txt'), 'w').write(cuid)
    for n in ('Extras.itdb', 'ids.tsv', 'cuid.txt'):
        os.replace(os.path.join(tmpdir, n), os.path.join(salida, n))
    os.rmdir(tmpdir)
    print(f'exportado: {hechas} pistas, config "{nombre}" (motor={type(motor).__name__}), {time.time() - inicio:.0f} s → {salida}')


if __name__ == '__main__':
    main()
