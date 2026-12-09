# 01. Los cimientos: Sustain

Antes de escribir una sola línea propia, el 26 de noviembre de 2026 había que responder una pregunta de ingeniería básica: ¿construir un gestor musical desde cero o partir de un proyecto existente?

Escribir desde cero un reproductor serio para Linux con interfaz densa, motor de audio sin pausas, indexador de etiquetas, base de datos transaccional, listas inteligentes y lector/escritor de iPod no es un proyecto de fin de semana; son años de trabajo. Por suerte, existía **[Sustain](https://github.com/open-sustain/sustain)** (`open-sustain/sustain`), creado por **AnnoyingTechnology** y sus colaboradores bajo licencia `GPL-3.0-or-later`.

## Qué era Sustain en el commit `b3a4149`

El punto de partida exacto de Sustain-AFC es el commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` del **25 de noviembre de 2026** (829 commits de historia original que se conservan íntegros en este repositorio con sus autores originales).

En ese punto, Sustain ya tenía alrededor de 190 000 líneas de Rust muy bien ordenadas y decisiones de diseño difíciles de mejorar:

- **Rust + GTK4 + GStreamer:** nativo de Linux, rápido, sin Electron ni navegadores embebidos.
- **SQLite como fuente de verdad:** una vez importada una canción, la base de datos local manda. Las etiquetas del archivo se leen al importar y se escriben de vuelta solo como cortesía; las estadísticas de escucha (reproducciones, saltos, fechas) viven solo en SQLite.
- **Arquitectura modular en `crates/`:** separación limpia entre dominio (`crates/domain`), persistencia (`crates/library_store`), ejecución en segundo plano (`crates/app_runtime`), audio (`crates/playback`, `crates/dsp`), metadatos (`crates/metadata`, `crates/metadata_remote`), búsqueda (`crates/search`), interfaz (`crates/ui_gtk`) e iPod (`crates/ipod`).
- **Higiene estricta del espacio de trabajo:** `unsafe_code = "deny"` en todo el proyecto, Clippy pedantic y reglas de restricción activas (`unwrap_used`, `panic`, `todo`), y operaciones de archivo seguras mediante enlaces duros (*hard links*) sin sobrescritura destructiva.
- **Funciones ya maduras:** tabla densa de canciones, cuadrícula de álbumes, dos modos de biblioteca (*No tocar mis archivos* y *Mantener mi biblioteca organizada*), listas inteligentes básicas, reproducción sin pausas, ReplayGain, importación de CD y un escritor beta de iPod Classic.

## Qué faltaba para nuestro caso de uso

Sustain era una base excelente, pero todavía joven (había comenzado en mayo de 2026). Al compararlo con lo que necesitaba una migración real desde iTunes con varios modelos de iPod, aparecieron brechas grandes:

1. **iPod en un solo sentido:** el escritor de iPod Classic estaba en beta y solo trabajaba sobre un iPod vacío o escrito por él; no leía reproducciones, saltos ni estrellas de vuelta hacia la biblioteca.
2. **Sin transcodificación al vuelo:** omitía los archivos que el iPod no entendía (como FLAC) en lugar de convertirlos a AAC con caché.
3. **Modelos de iPod ausentes:** no había soporte completo para iPod nano 6G (firma HashAB y gestión de espacio ajustado) ni para iPod shuffle 4G (VoiceOver y volumen manual).
4. **Listas inteligentes sin grupos anidados:** soportaba *todas* o *cualquiera*, pero no grupos anidados ni la traducción fiel de bibliotecas complejas de iTunes.
5. **Sin Genius local, sin Last.fm integrado, sin Cover Flow y sin traducción al español.**

## Por qué divergir como proyecto independiente

Sustain cambiaba muy rápido y nuestro objetivo implicaba decisiones muy específicas: soporte profundo de tres familias de iPod distintas, interfaz táctil cómoda en 1366×768, motor local de Genius y empaquetado para Debian 13. Mantener eso como parches flotantes habría sido inviable.

Por eso se tomó la decisión de partir de `b3a4149` como proyecto independiente (**Sustain300e** en desarrollo privado, publicado como **Sustain-AFC**), conservando intacta la licencia `GPL-3.0-or-later`, el historial completo de los 829 commits originales y el reconocimiento explícito a AnnoyingTechnology y a todos los colaboradores de Sustain. Sin sus cimientos, este libro no existiría.
