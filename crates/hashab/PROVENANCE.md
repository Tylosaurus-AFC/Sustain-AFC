# Procedencia y avisos de HashAB

`vendor/hashab` incorpora la implementación C de Dylan Staley del proyecto
[dstaley/hashab](https://github.com/dstaley/hashab). Su
[LICENSE](https://github.com/dstaley/hashab/blob/main/LICENSE), conservado en
`vendor/hashab/LICENSE`, dedica el código al dominio público mediante Unlicense.
El registro de incorporación no fijó el commit upstream; no se declara una
revisión exacta sin evidencia. Los vectores de prueba de `src/lib.rs` proceden
de los datos de referencia públicos de HashAB, no de dispositivos del usuario.

La envoltura Rust de Sustain300e usa GPL-3.0-or-later. La compilación enlaza el
C dentro del ejecutable, por lo que este aviso y `vendor/hashab/LICENSE` deben
acompañarlo. Cargo-about ignora este crate privado del workspace y no recoge
estos avisos automáticamente.

## Aviso adicional de `vendor/hashab/edonr.c`

El archivo conserva el siguiente aviso permisivo, que es adicional a Unlicense:

```text
Copyright (c) 2011, Aleksey Kravchenko <rhash.admin@gmail.com>

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE
OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
```

La identificación del autor y su contacto son atribución de terceros, no datos
privados de la instalación.
