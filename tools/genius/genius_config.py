#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain300e: rutas públicas y configuración compartida, sin secretos incorporados."""
import json
import os
from pathlib import Path
import sqlite3


def xdg(variable, fallback):
    value = Path(os.environ.get(variable, ''))
    return value if value.is_absolute() else Path.home() / fallback


IDENTITY = os.environ.get('SUSTAIN_XDG_NAME', 'sustain-afc')
DATA_DIR = Path(os.environ.get('SUSTAIN_GENIUS_DATA_DIR') or
                os.environ.get('SUSTAIN300E_DIR') or
                xdg('XDG_DATA_HOME', '.local/share') / IDENTITY).expanduser().resolve()
CONFIG_DIR = Path(os.environ.get('SUSTAIN_GENIUS_CONFIG_DIR') or
                  xdg('XDG_CONFIG_HOME', '.config') / IDENTITY).expanduser().resolve()
CACHE_DIR = Path(os.environ.get('SUSTAIN_GENIUS_CACHE_DIR') or
                 xdg('XDG_CACHE_HOME', '.cache') / IDENTITY).expanduser().resolve()
DATABASE = str(Path(os.environ.get('SUSTAIN_GENIUS_DATABASE') or
                    DATA_DIR / 'library.sqlite').expanduser().resolve())
CACHE = str(CACHE_DIR / 'lastfm-similares.json')


def read_json(path):
    with open(path, encoding='utf-8') as stream:
        return json.load(stream)


def write_json(path, value):
    temporary = str(path) + '.tmp'
    with open(temporary, 'w', encoding='utf-8') as stream:
        json.dump(value, stream, ensure_ascii=False)
    os.replace(temporary, path)


def open_database(path):
    # El URI escapado admite espacios, # y ? sin cambiar el archivo abierto.
    return sqlite3.connect(Path(path).resolve().as_uri() + '?mode=ro', uri=True)


def api_key():
    key = os.environ.get('LASTFM_API_KEY', '').strip()
    if not key:
        try:
            credentials = Path(os.environ.get('SUSTAIN_GENIUS_CREDENTIALS_FILE') or CONFIG_DIR / 'lastfm.json')
            with credentials.open(encoding='utf-8') as stream:
                key = json.load(stream).get('api_key', '').strip()
        except (OSError, ValueError, AttributeError):
            pass
    if not key:
        raise SystemExit('Configure Last.fm en la app o LASTFM_API_KEY; puede usar --offline sin credenciales.')
    return key
