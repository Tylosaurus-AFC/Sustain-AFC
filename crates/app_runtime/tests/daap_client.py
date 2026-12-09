#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Sustain300e: cliente real libdmapsharing (el mismo motor DAAP de Rhythmbox).
import sys
import wave
from pathlib import Path
from urllib.request import Request, urlopen
import gi
gi.require_version('Dmap', '4.0')
gi.require_version('Gst', '1.0')
from gi.repository import Dmap, GObject, GLib, Gst

# WAV sintético, sin datos personales ni salida de sonido.
with wave.open(str(Path(sys.argv[2]) / "audio.mp3"), "wb") as audio:
    audio.setparams((1, 2, 8000, 0, "NONE", "not compressed"))
    audio.writeframes(b"\x00\x00" * 800)

class Record(GObject.Object, Dmap.Record, Dmap.AvRecord):
    __gproperties__ = {}
    for prop in Dmap.AvRecord.__info__.get_properties():
        name = prop.get_name()
        tag = prop.get_type().get_tag()
        flags = GObject.ParamFlags.READWRITE
        if tag == 13:
            spec = (str, name, name, '', flags)
        elif tag == 1:
            spec = (bool, name, name, False, flags)
        elif tag == 15:
            spec = (GLib.Array, name, name, flags)
        elif tag == 16:
            spec = (Dmap.MediaKind, name, name, Dmap.MediaKind.MUSIC, flags)
        else:
            kind = GObject.TYPE_UINT64 if tag == 9 else GObject.TYPE_INT64 if tag == 8 else int
            limit = 2**64-1 if tag == 9 else 2**63-1 if tag == 8 else 2**31-1
            spec = (kind, name, name, 0, limit, 0, flags)
        __gproperties__[name] = spec
    def __init__(self):
        super().__init__()
        self.values = {}
    def do_get_property(self, prop):
        return self.values.get(prop.name, prop.default_value)
    def do_set_property(self, prop, value):
        self.values[prop.name] = value

class Factory(GObject.Object, Dmap.RecordFactory):
    def do_create(self, *args):
        return Record()

class Db(GObject.Object, Dmap.Db):
    def __init__(self):
        super().__init__()
        self.records = {}
    def do_add(self, record):
        key = len(self.records) + 1
        self.records[key] = record
        return key
    def do_add_with_id(self, record, key):
        self.records[key] = record
        return key
    def do_count(self):
        return len(self.records)
    def do_lookup_by_id(self, key):
        return self.records.get(key)
    def do_foreach(self, callback, data):
        for key, record in self.records.items():
            callback(key, record, data)

db, factory = Db(), Factory()
connection = Dmap.AvConnection.new('Prueba Sustain300e', '127.0.0.1', int(sys.argv[1]), db, factory)
loop = GLib.MainLoop()
result = []
def complete(connection, success, reason, *args):
    result.append((success, reason))
    loop.quit()
def timeout():
    loop.quit()
    return False
GLib.timeout_add_seconds(15, timeout)
connection.start(complete, None)
loop.run()
assert result and result[0][0], result
assert len(db.records) == 1, db.records
record = next(iter(db.records.values()))
assert record.props.title == 'Canción de prueba', record.values
assert record.props.songartist == 'Artista', record.values
assert record.props.duration == 1, record.values
print('libdmapsharing: conexión, catálogo y metadatos correctos')

uri = record.props.location.replace('daap://', 'http://', 1)
with urlopen(Request(uri, headers={'Range': 'bytes=0-3'}), timeout=5) as response:
    assert response.status == 206
    assert response.read() == b'RIFF'
Gst.init(None)
pipeline = Gst.parse_launch(f'uridecodebin uri="{uri}" ! audioconvert ! fakesink name=sink sync=false signal-handoffs=true')
buffers = []
pipeline.get_by_name('sink').connect('handoff', lambda *args: buffers.append(True))
pipeline.set_state(Gst.State.PLAYING)
message = pipeline.get_bus().timed_pop_filtered(10 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR)
pipeline.set_state(Gst.State.NULL)
assert message is not None and message.type == Gst.MessageType.EOS, message.parse_error() if message else 'timeout'
assert buffers, 'No se decodificó audio'
print('GStreamer: streaming HTTP y decodificación hasta EOS correctos')
