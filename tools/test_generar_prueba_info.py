"""Sustain300e: verifica el juego ficticio y las fechas móviles de CL-29."""
from datetime import date
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import runpy

generar = runpy.run_path(str(Path(__file__).with_name("generar-prueba-info.py")))["generar"]


class PruebaInfo(unittest.TestCase):
    def test_juego_reproducible_y_fechas(self):
        referencia = Path(__file__).resolve().parents[1] / "crates/device_sync/tests/fixtures/prueba-info"
        with TemporaryDirectory() as temporal:
            destino = Path(temporal)
            generar(destino, date(2026, 12, 3))
            archivos = sorted(p for p in destino.rglob("*") if p.is_file())
            self.assertEqual(len(archivos), 8)
            for archivo in archivos:
                self.assertEqual(archivo.read_bytes(), (referencia / archivo.relative_to(destino)).read_bytes())
            with self.assertRaises(FileExistsError):
                generar(destino, date(2026, 12, 4))

    def test_fechas_cruzan_el_fin_de_ano(self):
        with TemporaryDirectory() as temporal:
            destino = Path(temporal)
            generar(destino, date(2026, 12, 30))
            for numero, dia in enumerate(("20270101", "20270106", "20270111"), 1):
                evento = (destino / f"calendarios/prueba-{numero}.ics").read_text()
                self.assertIn(f"DTSTART:{dia}T100000", evento)
                self.assertIn(f"DTEND:{dia}T110000", evento)


if __name__ == "__main__":
    unittest.main()
