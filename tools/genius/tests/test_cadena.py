#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain300e: regresiones de la cadena pública exclusivamente con datos ficticios."""
import hashlib
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from biblioteca import crear

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))


class Cadena(unittest.TestCase):
    def ejecutar(self, root, cantidad, audio):
        data = root / 'datos con espacios # y ?'
        data.mkdir()
        db = data / 'biblioteca #?.sqlite'
        crear(db, cantidad, audio)
        before = hashlib.sha256(db.read_bytes()).digest()
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(('SUSTAIN', 'GENIUS', 'LASTFM'))}
        env.update(HOME=str(root), PYTHONUTF8='1')
        # Cualquier intento de red en un subproceso hace fallar la prueba offline.
        guard = root / 'guard'
        guard.mkdir()
        (guard / 'sitecustomize.py').write_text(
            'import socket\n'
            'def forbidden(*args, **kwargs):\n'
            '    raise RuntimeError("La prueba offline intentó usar red")\n'
            'socket.socket.connect = forbidden\n', encoding='utf-8')
        env['PYTHONPATH'] = str(guard)
        cmd = ['bash', str(TOOLS / 'genius_actualizar.sh'), '--offline', '--data-dir', str(data),
               '--database', str(db), '--cache-dir', str(root / 'cache'), '--config-dir', str(root / 'config')]
        for _ in range(2):
            subprocess.run(cmd, check=True, env=env, capture_output=True)
        self.assertEqual(before, hashlib.sha256(db.read_bytes()).digest(), 'SQLite debe permanecer intacto')
        result = json.loads((data / 'genius-datos.json').read_text())
        self.assertEqual(len(result['pistas']), cantidad)
        ids = (data / 'genius-sustain/ids.tsv').read_text()
        for marker in ['activo', 'mixes-activo']:
            (data / 'genius-sustain' / marker).touch()
        subprocess.run(cmd, check=True, env=env, capture_output=True)
        self.assertEqual(ids, (data / 'genius-sustain/ids.tsv').read_text(), 'IDs estables')
        self.assertTrue((data / 'genius-sustain/activo').exists())
        self.assertTrue((data / 'genius-sustain/mixes-activo').exists())
        with closing(sqlite3.connect(data / 'genius-sustain/Extras.itdb')) as graph:
            self.assertEqual(graph.execute('SELECT count(*) FROM genius_metadata').fetchone()[0], cantidad)

    def test_cadena_con_audio_sin_audio_y_vacia(self):
        for cantidad, audio in [(36, True), (6, False), (0, False)]:
            with self.subTest(cantidad=cantidad, audio=audio), tempfile.TemporaryDirectory() as tmp:
                self.ejecutar(Path(tmp), cantidad, audio)

    def test_deezer_completa_solo_lo_que_falta(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            db = root / 'library.sqlite'
            crear(db, 3)
            env = {'SUSTAIN_GENIUS_DATABASE': str(db), 'SUSTAIN_GENIUS_CACHE_DIR': tmp}
            with patch.dict(os.environ, env):
                for name in ['genius_config', 'genius_deezer']:
                    sys.modules.pop(name, None)
                import genius_deezer
                from urllib.parse import urlparse, parse_qs
                import io
                calls = []

                def response(request, timeout):
                    url = urlparse(request.full_url)
                    self.assertEqual(url.netloc, 'api.deezer.com')
                    calls.append(url.path)
                    if url.path == '/search/artist':
                        name = parse_qs(url.query)['q'][0]
                        payload = {'data': [{'id': 7, 'name': name.upper(), 'nb_fan': 3}]}
                    else:
                        payload = {'data': [{'name': 'Otro'}, {'name': 'Otro más'}]}
                    return io.BytesIO(json.dumps(payload).encode())

                with patch('urllib.request.urlopen', side_effect=response), patch('time.sleep'):
                    self.assertEqual(genius_deezer.main(), 0)
                    count = len(calls)
                    self.assertEqual(genius_deezer.main(), 0)
                    self.assertEqual(len(calls), count, 'la segunda pasada usa solo caché')
                cache = json.loads((root / 'lastfm-similares.json').read_text(encoding='utf-8'))
                self.assertTrue(cache['artistas'])
                self.assertEqual(next(iter(cache['artistas'].values()))[0], ['Otro', 1.0])
                with patch('urllib.request.urlopen', side_effect=OSError), patch('time.sleep'):
                    cache['artistas'], cache['deezer'] = {}, {}
                    (root / 'lastfm-similares.json').write_text(json.dumps(cache), encoding='utf-8')
                    genius_deezer.main()  # sin red termina, no se queda reintentando


if __name__ == '__main__':
    unittest.main()
