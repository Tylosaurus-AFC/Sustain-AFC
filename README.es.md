<p align="center">
  <img src="data/icons/io.github.tylosaurus_afc.SustainAFC.svg" alt="Icono de Sustain-AFC" width="112" height="112" />
</p>

<h1 align="center">Sustain-AFC</h1>

<p align="center">
  <strong>Your music. Your library. Your iPod.</strong>
</p>

<p align="center">
  <a href="README.md">English</a> · <em>Español</em> · <a href="https://tylosaurus-afc.github.io/Sustain-AFC/">Sitio web</a> · <a href="https://tylosaurus-afc.github.io/Sustain-AFC/libro/es/">Manual y libro técnico</a>
</p>

---

**Sustain-AFC** es un gestor de biblioteca musical, reproductor y suite de sincronización para iPod nativo de Linux, escrito en Rust con GTK4 y GStreamer. Está pensado para ti si conservas archivos de música locales, valoras tus contadores de reproducción, estrellas y listas inteligentes, y sigues usando iPods clásicos sin suscripciones en la nube, telemetría ni cuentas obligatorias.

## Procedencia

Sustain-AFC es un derivado independiente de [Sustain](https://github.com/open-sustain/sustain) (`open-sustain/sustain`), creado por **AnnoyingTechnology** y sus colaboradores.

```text
open-sustain/sustain (commit b3a41491b0eb2cf8845c718fce49b2284da2032a, 25 nov 2026)
   │
   ▼
Sustain300e (repositorio privado de desarrollo)
   │
   ▼
Sustain-AFC (repositorio público de lanzamiento)
```

La atribución completa y el límite exacto entre el Sustain original y nuestras aportaciones están documentados en [ORIGIN.md](ORIGIN.md).

## Filosofía

- **Primero local:** SQLite es la fuente de verdad de tu biblioteca, valoraciones, listas y estadísticas de escucha. Tus archivos siguen siendo tuyos.
- **Sin candados ni rastreo:** Funciona sin conexión por omisión. Sin anuncios, sin cuentas obligatorias, sin telemetría. Las integraciones en línea (Last.fm, MusicBrainz, AcoustID, LRClib) son estrictamente opcionales.
- **Valores por omisión conservadores:** Sustain-AFC no reescribe tu iPod, no reorganiza tus carpetas ni borra duplicados a menos que se lo pidas explícitamente.
- **Compatibilidad honesta:** Documentamos qué se ha probado físicamente, qué se verificó solo en código o estructura y qué no está soportado.

## Funciones principales

- **Vistas clásicas de biblioteca:** Tabla densa y ordenable de Canciones, cuadrícula de Álbumes y **Cover Flow**, discografías por Artistas, Géneros y Compositores, navegador de columnas y valoración con estrellas (incluyendo valoración de álbum).
- **Listas y listas inteligentes:** Listas manuales, carpetas, importación de listas XML de iTunes (vinculadas con canciones ya indexadas), reglas anidadas (grupos todas/cualquiera), fechas relativas, actualización en vivo e importación/exportación en JSON.
- **Reproducción y DSP:** Reproducción nativa con GStreamer (FLAC, ALAC, AAC, MP3, Ogg, Opus, WAV), reproducción sin pausas (*gapless*), ReplayGain / Sound Check, ecualizador de 10 bandas, visualizador a pantalla completa y salida a Google Cast.
- **Genius y Genius Mixes:** Motor local de similitud y mezclas continuas que funcionan sin conexión en el escritorio y se exportan a los iPods compatibles.
- **Sincronización con iPod:** Importación de reproducciones, saltos y valoraciones admitidas durante la sincronización (shuffle no tiene estrellas); transcodificación al vuelo con caché (por ejemplo, de FLAC/ALAC a AAC); proyección de Sound Check; generación de VoiceOver (shuffle 4G); vista previa y respaldos automáticos antes de escribir.
- **Más allá de la música:** Podcasts, audiolibros, videos musicales, notas de voz (excluidas de Last.fm e iPod), importación y grabación de CD, scrobbling integrado a Last.fm y biblioteca compartida en red local (DAAP).

## Plataforma e iPods admitidos

- **Sistema operativo:** Solo Linux. El objetivo de referencia es **Debian 13 (Trixie) `amd64`** con GNOME / GTK4. Windows y macOS están fuera de alcance.
- **iPods admitidos:** El soporte de hardware varía estrictamente según el modelo y su firmware (iPod Classic, iPod nano 6G e iPod shuffle 4G tienen distintos niveles de verificación). **No asumas que tu modelo está soportado sin revisar antes la [Matriz de compatibilidad](docs/es/src/compatibilidad.md).**

## Descarga e instalación (Debian 13 `amd64`)

Versión documentada: **1.0.0-beta.1** (beta). Instala solo el archivo de la versión que quieras; evita que el comodín incluya varios paquetes de versiones distintas.

Descarga el paquete `.deb` más reciente desde [GitHub Releases](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases) e instálalo con `apt` para que resuelva automáticamente las dependencias obligatorias (GTK4, GStreamer, etc.):

```bash
sudo apt install ./sustain-afc_*.deb
```

Para actualizar, instala el `.deb` nuevo del mismo modo. Para desinstalar:

```bash
sudo apt remove sustain-afc
```

Avahi y las herramientas del llavero para Last.fm son paquetes opcionales; consulta la guía de instalación. La escritura en iPod está desactivada por omisión y se habilita en el Resumen del dispositivo.

Consulta la guía de [Primeros pasos](docs/es/src/primeros-pasos/instalacion.md) para la configuración inicial, importar listas de iTunes o [compilar desde el código fuente](docs/es/src/desarrollo.md).

## Documentación

- **Sitio web:** [tylosaurus-afc.github.io/Sustain-AFC](https://tylosaurus-afc.github.io/Sustain-AFC/)
- **Manual de usuario y libro técnico:**
  - [Edición en español](docs/es/src/SUMMARY.md) ([web](https://tylosaurus-afc.github.io/Sustain-AFC/libro/es/))
  - [English edition](docs/en/src/SUMMARY.md) ([web](https://tylosaurus-afc.github.io/Sustain-AFC/libro/en/))
- **Matriz de compatibilidad:** [Español](docs/es/src/compatibilidad.md) · [English](docs/en/src/compatibilidad.md)

## Limitaciones conocidas

- **Sin soporte DRM:** Los archivos `.m4p` de FairPlay, pistas de suscripción de Apple Music y audiolibros con DRM no se pueden reproducir ni sincronizar.
- **Sin dispositivos iOS:** iPhone, iPad e iPod touch no están soportados.
- **No se distribuye firmware ni juegos:** Sustain-AFC nunca distribuye firmware de Apple, llaves criptográficas ni juegos comerciales de iPod.
- **Estado beta:** Mantén siempre un respaldo externo de tu música y de tu iPod antes de sincronizar.

## Cómo colaborar y gobernanza

Las contribuciones, reportes de errores y mejoras de documentación son bienvenidos. Por favor lee:

- [CONTRIBUTING.md](CONTRIBUTING.md) — Cómo funcionan los issues, pull requests y el flujo con el desarrollo privado conservando tu autoría.
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — Normas de convivencia.
- [SECURITY.md](SECURITY.md) — Reporte responsable de vulnerabilidades.
- [ROADMAP.md](ROADMAP.md) y [CHANGELOG.md](CHANGELOG.md) — Rumbo del proyecto e historial de versiones.

## Licencia y aviso legal

Sustain-AFC se distribuye bajo la licencia **GNU General Public License v3.0 o posterior** (`GPL-3.0-or-later`). Consulta [LICENSE](LICENSE) para el texto completo y [NOTICE.md](NOTICE.md) para los avisos de marcas registradas.

Apple, iTunes, iPod y Cover Flow son marcas registradas de Apple Inc. en EE. UU. y otros países. Sustain-AFC es un proyecto independiente de código abierto y no está afiliado, respaldado ni patrocinado por Apple Inc.
