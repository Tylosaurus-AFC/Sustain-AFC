#!/usr/bin/python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Sustain300e: prueba automática de interoperabilidad DAAP (DMAP binario + streaming Range + libdmapsharing).
import base64
import os
import struct
import sys
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

CONTAINER_TAGS = {
    "msrv", "mccr", "mdcl", "mlog", "mupd", "avdb", "adbs", "aply", "apso",
    "mlcl", "mlit",
}
UINT_TAGS = {
    "mstt", "mpro", "apro", "msau", "mslr", "mstm", "msdc", "msup", "msex",
    "msbr", "msqy", "msix", "msrs", "mlid", "musr", "muty", "mtco", "mrco",
    "miid", "mper", "mikd", "mimc", "mctc", "astm", "astn", "asyr", "abpl",
    "mcti", "mpco", "mcty",
}


def parse_dmap(data: bytes):
    """Decodifica una secuencia de átomos DMAP (tag de 4 bytes + longitud u32 BE + valor)."""
    items = []
    pos = 0
    end = len(data)
    while pos + 8 <= end:
        tag = data[pos : pos + 4].decode("ascii")
        length = struct.unpack(">I", data[pos + 4 : pos + 8])[0]
        pos += 8
        assert pos + length <= end, f"Átomo DMAP truncado: {tag} ({length} bytes)"
        payload = data[pos : pos + length]
        pos += length
        if tag in CONTAINER_TAGS:
            value = parse_dmap(payload)
        elif tag in UINT_TAGS:
            if length == 1:
                value = payload[0]
            elif length == 2:
                value = struct.unpack(">H", payload)[0]
            elif length == 4:
                value = struct.unpack(">I", payload)[0]
            elif length == 8:
                value = struct.unpack(">Q", payload)[0]
            else:
                value = payload
        else:
            value = payload.decode("utf-8", errors="replace")
        items.append((tag, value))
    assert pos == end, f"Bytes sobrantes al final de DMAP: {end - pos}"
    return items


def first_tag(nodes, tag):
    for key, value in nodes:
        if key == tag:
            return value
    raise AssertionError(f"Falta el átomo DMAP '{tag}' en {[k for k, _ in nodes]}")


def all_tags(nodes, tag):
    return [value for key, value in nodes if key == tag]


def http_get(port: int, path: str, method: str = "GET", headers=None):
    req = Request(f"http://127.0.0.1:{port}{path}", method=method, headers=headers or {})
    try:
        with urlopen(req, timeout=5) as resp:
            return resp.status, dict(resp.headers.items()), resp.read()
    except HTTPError as err:
        return err.code, dict(err.headers.items()), err.read()


def verify_open_library(port: int, root: Path):
    # 1. /server-info
    status, headers, body = http_get(port, "/server-info")
    assert status == 200, status
    assert headers.get("DAAP-Server") == os.environ["SUSTAIN_TEST_APP_NAME"], headers
    msrv = first_tag(parse_dmap(body), "msrv")
    assert first_tag(msrv, "mstt") == 200
    assert first_tag(msrv, "minm") == "Biblioteca Prueba"
    assert first_tag(msrv, "mpro") == 0x00020000
    assert first_tag(msrv, "apro") == 0x00030000
    assert first_tag(msrv, "msau") == 0
    assert first_tag(msrv, "msdc") == 1

    # 2. /content-codes
    status, _, body = http_get(port, "/content-codes")
    assert status == 200, status
    mccr = first_tag(parse_dmap(body), "mccr")
    assert first_tag(mccr, "mstt") == 200
    codes = {first_tag(mdcl, "mcnm") for mdcl in all_tags(mccr, "mdcl")}
    for expected in ("mstt", "miid", "minm", "asar", "asal", "astm", "aply", "apso", "mikd"):
        assert expected in codes, f"Falta código {expected}"

    # 3. /login y /update
    status, _, body = http_get(port, "/login")
    assert status == 200, status
    mlog = first_tag(parse_dmap(body), "mlog")
    assert first_tag(mlog, "mstt") == 200
    session_id = first_tag(mlog, "mlid")
    assert session_id >= 1

    status, _, body = http_get(port, f"/update?session-id={session_id}&revision-number=1")
    assert status == 200, status
    mupd = first_tag(parse_dmap(body), "mupd")
    assert first_tag(mupd, "mstt") == 200
    assert first_tag(mupd, "musr") >= 1

    # 4. /databases
    status, _, body = http_get(port, f"/databases?session-id={session_id}")
    assert status == 200, status
    avdb = first_tag(parse_dmap(body), "avdb")
    assert first_tag(avdb, "mstt") == 200
    dbs = all_tags(first_tag(avdb, "mlcl"), "mlit")
    assert len(dbs) == 1
    assert first_tag(dbs[0], "miid") == 1
    assert first_tag(dbs[0], "mimc") == 3
    assert first_tag(dbs[0], "mctc") == 3  # base + 2 listas

    # 5. /databases/1/items
    status, _, body = http_get(port, f"/databases/1/items?session-id={session_id}")
    assert status == 200, status
    adbs = first_tag(parse_dmap(body), "adbs")
    assert first_tag(adbs, "mtco") == 3
    assert first_tag(adbs, "mrco") == 3
    tracks = {first_tag(row, "miid"): row for row in all_tags(first_tag(adbs, "mlcl"), "mlit")}
    assert set(tracks.keys()) == {10, 20, 30}
    assert first_tag(tracks[10], "minm") == "Primera Canción"
    assert first_tag(tracks[10], "asar") == "Banda Alfa"
    assert first_tag(tracks[10], "asal") == "Disco Uno"
    assert first_tag(tracks[10], "asgn") == "Rock"
    assert first_tag(tracks[10], "astm") == 1500
    assert first_tag(tracks[10], "asfm") == "wav"
    assert first_tag(tracks[10], "astn") == 1
    assert first_tag(tracks[10], "asyr") == 2021

    # 6. /databases/1/containers y /databases/1/containers/<id>/items
    status, _, body = http_get(port, f"/databases/1/containers?session-id={session_id}")
    assert status == 200, status
    aply = first_tag(parse_dmap(body), "aply")
    containers = {first_tag(row, "miid"): row for row in all_tags(first_tag(aply, "mlcl"), "mlit")}
    assert set(containers.keys()) == {1, 4, 5}, containers.keys()
    assert first_tag(containers[1], "abpl") == 1
    assert first_tag(containers[1], "mimc") == 3
    assert first_tag(containers[4], "minm") == "Favoritas"
    assert first_tag(containers[4], "abpl") == 0
    assert first_tag(containers[4], "mimc") == 2
    assert first_tag(containers[5], "minm") == "Recientes"
    assert first_tag(containers[5], "mimc") == 1

    status, _, body = http_get(port, f"/databases/1/containers/4/items?session-id={session_id}")
    assert status == 200, status
    apso = first_tag(parse_dmap(body), "apso")
    rows = all_tags(first_tag(apso, "mlcl"), "mlit")
    assert [first_tag(r, "miid") for r in rows] == [10, 20]
    assert [first_tag(r, "mcti") for r in rows] == [1, 2]
    assert all(first_tag(r, "mikd") == 2 for r in rows)

    status, _, body = http_get(port, f"/databases/1/containers/5/items?session-id={session_id}")
    assert status == 200, status
    apso_rec = first_tag(parse_dmap(body), "apso")
    rows_rec = all_tags(first_tag(apso_rec, "mlcl"), "mlit")
    assert [first_tag(r, "miid") for r in rows_rec] == [20]

    # 7. Streaming completo, HEAD y Range (simple, intermedio, abierto, sufijo, inválido)
    expected_bytes = (root / "alfa" / "uno.wav").read_bytes()
    size = len(expected_bytes)

    status, headers, body = http_get(port, f"/databases/1/items/10.wav?session-id={session_id}")
    assert status == 200, status
    assert headers.get("Accept-Ranges") == "bytes"
    assert body == expected_bytes

    status, headers, body = http_get(port, "/databases/1/items/10.wav", method="HEAD")
    assert status == 200, status
    assert body == b""
    assert int(headers.get("Content-Length", "0")) == size

    status, headers, body = http_get(port, "/databases/1/items/10.wav", headers={"Range": "bytes=0-15"})
    assert status == 206, status
    assert headers.get("Content-Range") == f"bytes 0-15/{size}"
    assert body == expected_bytes[0:16]

    status, headers, body = http_get(port, "/databases/1/items/10.wav", headers={"Range": "bytes=100-199"})
    assert status == 206, status
    assert headers.get("Content-Range") == f"bytes 100-199/{size}"
    assert body == expected_bytes[100:200]

    status, headers, body = http_get(port, "/databases/1/items/10.wav", headers={"Range": "bytes=100-"})
    assert status == 206, status
    assert headers.get("Content-Range") == f"bytes 100-{size - 1}/{size}"
    assert body == expected_bytes[100:]

    status, headers, body = http_get(port, "/databases/1/items/10.wav", headers={"Range": "bytes=-32"})
    assert status == 206, status
    assert headers.get("Content-Range") == f"bytes {size - 32}-{size - 1}/{size}"
    assert body == expected_bytes[-32:]

    status, _, _ = http_get(port, "/databases/1/items/10.wav", headers={"Range": "bytes=9999999-"})
    assert status == 416, status

    # 8. /logout
    status, _, _ = http_get(port, f"/logout?session-id={session_id}")
    assert status == 204, status
    print("DAAP binario (biblioteca abierta): todos los endpoints y Range correctos")


def verify_libdmapsharing_if_available(port: int):
    try:
        import gi
        gi.require_version("Dmap", "4.0")
        gi.require_version("Gst", "1.0")
        from gi.repository import Dmap, GLib, GObject, Gst
    except Exception:
        print("libdmapsharing/GStreamer no disponibles en este entorno; omitiendo verificación opcional")
        return

    class Record(GObject.Object, Dmap.Record, Dmap.AvRecord):
        __gproperties__ = {}
        for prop in Dmap.AvRecord.__info__.get_properties():
            name = prop.get_name()
            tag = prop.get_type().get_tag()
            flags = GObject.ParamFlags.READWRITE
            if tag == 13:
                spec = (str, name, name, "", flags)
            elif tag == 1:
                spec = (bool, name, name, False, flags)
            elif tag == 15:
                spec = (GLib.Array, name, name, flags)
            elif tag == 16:
                spec = (Dmap.MediaKind, name, name, Dmap.MediaKind.MUSIC, flags)
            else:
                kind = GObject.TYPE_UINT64 if tag == 9 else GObject.TYPE_INT64 if tag == 8 else int
                limit = 2**64 - 1 if tag == 9 else 2**63 - 1 if tag == 8 else 2**31 - 1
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
    connection = Dmap.AvConnection.new("Interoperabilidad Sustain300e", "127.0.0.1", port, db, factory)
    loop = GLib.MainLoop()
    result = []

    def complete(_conn, success, reason, *_args):
        result.append((success, reason))
        loop.quit()

    GLib.timeout_add_seconds(15, lambda: (loop.quit(), False)[1])
    connection.start(complete, None)
    loop.run()
    assert result and result[0][0], result
    assert len(db.records) == 3, db.records
    titles = {rec.props.title for rec in db.records.values()}
    assert titles == {"Primera Canción", "Segunda Canción", "Pista Oculta"}, titles

    first = next(rec for rec in db.records.values() if rec.props.title == "Primera Canción")
    assert first.props.songartist == "Banda Alfa"
    assert first.props.songalbum == "Disco Uno"
    uri = first.props.location.replace("daap://", "http://", 1)
    Gst.init(None)
    pipeline = Gst.parse_launch(
        f'uridecodebin uri="{uri}" ! audioconvert ! fakesink name=sink sync=false signal-handoffs=true'
    )
    buffers = []
    pipeline.get_by_name("sink").connect("handoff", lambda *_args: buffers.append(True))
    pipeline.set_state(Gst.State.PLAYING)
    message = pipeline.get_bus().timed_pop_filtered(
        10 * Gst.SECOND, Gst.MessageType.EOS | Gst.MessageType.ERROR
    )
    pipeline.set_state(Gst.State.NULL)
    assert message is not None and message.type == Gst.MessageType.EOS, (
        message.parse_error() if message else "timeout"
    )
    assert buffers, "GStreamer no decodificó audio"
    print("libdmapsharing + GStreamer: 3 pistas, metadatos y decodificación EOS correctos")


def verify_protected_filtered_library(port: int, password: str):
    # /server-info y /content-codes deben ser accesibles sin credenciales
    status, _, body = http_get(port, "/server-info")
    assert status == 200, status
    msrv = first_tag(parse_dmap(body), "msrv")
    assert first_tag(msrv, "msau") == 2

    status, _, _ = http_get(port, "/content-codes")
    assert status == 200, status

    # Sin credenciales o contraseña errónea -> 401
    status, headers, _ = http_get(port, "/login")
    assert status == 401, status
    assert "Basic" in headers.get("WWW-Authenticate", ""), headers

    bad_auth = base64.b64encode(b"usuario:incorrecta").decode("ascii")
    status, _, _ = http_get(port, "/login", headers={"Authorization": f"Basic {bad_auth}"})
    assert status == 401, status

    # Credenciales válidas -> solo lista "Favoritas" (pistas 10 y 20), pista 30 oculta (404)
    good_auth = base64.b64encode(f"usuario:{password}".encode("utf-8")).decode("ascii")
    auth_header = {"Authorization": f"Basic {good_auth}"}

    status, _, body = http_get(port, "/login", headers=auth_header)
    assert status == 200, status
    session_id = first_tag(first_tag(parse_dmap(body), "mlog"), "mlid")

    status, _, body = http_get(port, f"/databases/1/items?session-id={session_id}", headers=auth_header)
    assert status == 200, status
    adbs = first_tag(parse_dmap(body), "adbs")
    ids = {first_tag(row, "miid") for row in all_tags(first_tag(adbs, "mlcl"), "mlit")}
    assert ids == {10, 20}, ids

    status, _, body = http_get(port, f"/databases/1/containers?session-id={session_id}", headers=auth_header)
    assert status == 200, status
    aply = first_tag(parse_dmap(body), "aply")
    names = {first_tag(row, "minm") for row in all_tags(first_tag(aply, "mlcl"), "mlit")}
    assert names == {"Biblioteca Filtrada", "Favoritas"}, names

    status, _, _ = http_get(port, "/databases/1/items/30.wav", headers=auth_header)
    assert status == 404, status

    status, _, body = http_get(
        port,
        "/databases/1/items/10.wav",
        headers={**auth_header, "Range": "bytes=0-3"},
    )
    assert status == 206, status
    assert body == b"RIFF"
    print("DAAP protegido y filtrado por listas: autenticación, aislamiento y Range correctos")


def main():
    open_port = int(sys.argv[1])
    protected_port = int(sys.argv[2])
    root = Path(sys.argv[3])
    password = sys.argv[4]

    verify_open_library(open_port, root)
    verify_libdmapsharing_if_available(open_port)
    verify_protected_filtered_library(protected_port, password)


if __name__ == "__main__":
    main()
