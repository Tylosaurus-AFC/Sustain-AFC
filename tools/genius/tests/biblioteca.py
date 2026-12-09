#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sustain300e: biblioteca ficticia mínima, sin archivos de audio ni red."""
from pathlib import Path
from contextlib import closing
import sqlite3
import sys


def crear(path, cantidad=36, audio=True):
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript('''
            CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, artist TEXT, album TEXT,
                album_artist TEXT, genre TEXT, year INTEGER, duration_seconds REAL, rating INTEGER,
                play_count INTEGER, skip_count INTEGER, bpm_hundredths INTEGER,
                is_missing INTEGER DEFAULT 0, relative_path TEXT);
            CREATE TABLE track_acoustics (track_id INTEGER PRIMARY KEY, integrated_lufs REAL,
                loudness_range_lu REAL, onset_rate_hz REAL, low_band_ratio REAL, mid_band_ratio REAL,
                high_band_ratio REAL, low_band_variation REAL, tonalness REAL);
        ''')
        for i in range(1, cantidad + 1):
            artist = f'Orquesta Nube {i % 12}'
            db.execute('INSERT INTO tracks VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
                       (i, f'La noche de cristal {i}', artist, f'Constelación {i % 8}', artist,
                        'rock', 2000 + i % 7, 180 + i, 80, i % 4, i % 3, None, 0, f'ficcion/{i}.flac'))
            if audio and i % 4:
                db.execute('INSERT INTO track_acoustics VALUES (?,?,?,?,?,?,?,?,?)',
                           (i, -14 + i % 3, 5, 2.5, .3, .5, .2, .1, .8))


if __name__ == '__main__':
    crear(Path(sys.argv[1]))
