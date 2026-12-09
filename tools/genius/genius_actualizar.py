#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain300e: preparar Genius sin escribir la biblioteca, música ni dispositivos."""
import argparse
from contextlib import closing
from datetime import datetime
import fcntl
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--data-dir', help='Raíz de los datos auxiliares de la app')
    parser.add_argument('--database', help='Biblioteca SQLite de la app (solo lectura)')
    parser.add_argument('--cache-dir', help='Carpeta de lastfm-similares.json')
    parser.add_argument('--config-dir', help='Carpeta de lastfm.json de la app')
    parser.add_argument('--offline', action='store_true', help='No consultar Last.fm')
    parser.add_argument('--config', default=os.environ.get('GENIUS_CONFIG', 'v2 final mejorado'))
    args = parser.parse_args()
    for attr, variable in [('data_dir', 'DATA_DIR'), ('database', 'DATABASE'),
                           ('cache_dir', 'CACHE_DIR'), ('config_dir', 'CONFIG_DIR')]:
        if value := getattr(args, attr):
            os.environ['SUSTAIN_GENIUS_' + variable] = str(Path(value).expanduser().resolve())
    from genius_config import DATA_DIR, CACHE_DIR, CACHE, DATABASE, open_database

    for variable in ['OMP_NUM_THREADS', 'OPENBLAS_NUM_THREADS', 'MKL_NUM_THREADS',
                     'NUMEXPR_NUM_THREADS', 'VECLIB_MAXIMUM_THREADS']:
        os.environ[variable] = '1'
    DATA_DIR.mkdir(parents=True, exist_ok=True)
    with (DATA_DIR / '.genius-actualizar.lock').open('w') as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print('Genius: ya hay una actualización en curso.')
            return
        # Comprobar el origen antes de respaldar o publicar resultados.
        with closing(open_database(DATABASE)) as db:
            db.execute('SELECT id FROM tracks LIMIT 1').fetchall()
        CACHE_DIR.mkdir(parents=True, exist_ok=True)
        if not Path(CACHE).exists():
            Path(CACHE).write_text('{}', encoding='utf-8')
        with (DATA_DIR / 'genius-actualizar.log').open('a', encoding='utf-8') as log:
            stamp = datetime.now().strftime('%Y%m%d-%H%M%S-%f')
            auto = os.environ.get('GENIUS_AUTO') == '1'
            suffix = ('auto-' if auto else '') + stamp
            log.write(f'== inicio {stamp}; configuración {args.config}\n')
            log.flush()
            for name in ['genius-datos.json', 'genius-sustain']:
                src = DATA_DIR / name
                if src.exists():
                    backup = DATA_DIR / (name + '.' + suffix)
                    if src.is_dir():
                        shutil.copytree(src, backup)
                    else:
                        shutil.copy2(src, backup)
                if auto:
                    for old in sorted(DATA_DIR.glob(name + '.auto-*'), reverse=True)[3:]:
                        if old.is_dir():
                            shutil.rmtree(old)
                        else:
                            old.unlink()

            def run(script, *params, optional=False):
                pause = os.environ.get('GENIUS_PAUSA_ARCHIVO')
                while pause and Path(pause).exists():
                    time.sleep(float(os.environ.get('GENIUS_PAUSA_ESPERA', '1')))
                result = subprocess.run([sys.executable, str(Path(__file__).parent / script), *params],
                                        stdout=log, stderr=log, check=False)
                log.flush()
                if result.returncode:
                    if optional:
                        log.write(f'Aviso: {script} falló; se conserva la caché local.\n')
                    else:
                        raise SystemExit(f'Genius: falló {script}; consulte {log.name}')

            if not (args.offline or os.environ.get('GENIUS_SIN_RED') == '1'):
                run('genius_lastfm.py', optional=True)
                run('genius_lastfm2.py', optional=True)
            with tempfile.TemporaryDirectory(prefix='.genius-', dir=DATA_DIR) as tmp:
                staging = Path(tmp)
                run('genius_datos.py', '--config', args.config, '--salida', str(staging / 'genius-datos.json'))
                run('genius_exportar.py', '--config', args.config, '--salida', str(staging / 'graph'),
                    '--previos', str(DATA_DIR / 'genius-sustain'))
                # Una biblioteca vacía tiene ids.tsv vacío y sigue siendo una exportación válida.
                with (staging / 'genius-datos.json').open(encoding='utf-8') as stream:
                    json.load(stream)
                target = DATA_DIR / 'genius-sustain'
                target.mkdir(exist_ok=True)
                for name in ['Extras.itdb', 'ids.tsv', 'cuid.txt']:
                    os.replace(staging / 'graph' / name, target / name)
                os.replace(staging / 'genius-datos.json', DATA_DIR / 'genius-datos.json')
            log.write('== fin; estado=0\n')
    print(f'Genius actualizado en {DATA_DIR}')


if __name__ == '__main__':
    main()
