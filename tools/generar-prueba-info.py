#!/usr/bin/env python3
"""Sustain300e: crea datos CL-29 ficticios, sin sobrescribir archivos existentes."""
import argparse
from datetime import date, timedelta
from pathlib import Path


def generar(destino, hoy):
    archivos = {}
    for numero, nombre, apellido in (
        (1, "Ángela", "Ficción"),
        (2, "José", "Imaginario"),
        (3, "Lucía", "Ensueño"),
    ):
        archivos[f"contactos/prueba-{numero}.vcf"] = (
            "BEGIN:VCARD\nVERSION:3.0\n"
            f"N:{apellido};{nombre};;;\nFN:PRUEBA {nombre} {apellido}\n"
            "ORG:Laboratorio ficticio CL-29\n"
            f"EMAIL;TYPE=INTERNET:prueba{numero}@example.invalid\n"
            "NOTE:Contacto ficticio para probar acentos. No es una persona real.\n"
            "END:VCARD\n"
        )
    for numero, dias, titulo in (
        (1, 2, "Café imaginario"),
        (2, 7, "Reunión de dragones"),
        (3, 12, "Excursión a la Luna"),
    ):
        dia = (hoy + timedelta(days=dias)).strftime("%Y%m%d")
        archivos[f"calendarios/prueba-{numero}.ics"] = (
            "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Sustain300e//CL-29 PRUEBA//ES\n"
            "BEGIN:VEVENT\n"
            f"UID:cl29-{dia}-{numero}@example.invalid\n"
            f"DTSTAMP:{hoy:%Y%m%d}T000000Z\n"
            f"DTSTART:{dia}T100000\nDTEND:{dia}T110000\n"
            f"SUMMARY:PRUEBA {titulo}\nLOCATION:Ciudad ficticia\n"
            "DESCRIPTION:Evento ficticio CL-29. Hora local del iPod.\n"
            "END:VEVENT\nEND:VCALENDAR\n"
        )
    archivos["notas/prueba-1.txt"] = (
        "PRUEBA CL-29: lista imaginaria\n"
        "Comprar café para un dragón.\nLlevar brújula a la Luna.\n"
        "Comprobar: á é í ó ú ü ñ ¿ ¡\nFIN DE NOTA 1\n"
    )
    archivos["notas/prueba-2.txt"] = (
        "PRUEBA CL-29: instrucciones ficticias\n"
        "Esta nota no contiene datos personales.\n"
        "Segunda línea: pingüino, canción y corazón.\nFIN DE NOTA 2\n"
    )
    # CRLF para vCard/iCalendar; TXT UTF-8 breve, muy por debajo de 4096 bytes.
    for relativo, texto in archivos.items():
        ruta = destino / relativo
        ruta.parent.mkdir(parents=True, exist_ok=True)
        with ruta.open("xb") as salida:
            salida.write(texto.replace("\n", "\r\n").encode("utf-8"))
        print(relativo)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destino", type=Path)
    parser.add_argument("--fecha", type=date.fromisoformat, default=date.today())
    args = parser.parse_args()
    generar(args.destino, args.fecha)
