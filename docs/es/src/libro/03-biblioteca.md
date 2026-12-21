# Del archivo a la canción

Un archivo es una secuencia de bytes. Una canción en la biblioteca también tiene identidad, estrellas, historia y pertenencia a listas. Cambiar `Faro.mp3` por una copia mejor no debería borrar veinte escuchas; desconectar un disco no debería vaciar la colección. El trabajo del gestor es mantener esas diferencias claras.

Sustain ya separaba el modelo de biblioteca de sus archivos. Sustain300e agregó, entre otras cosas, opciones de reproducción, casillas, carpeta de entrada y controles para trabajar sin escribir etiquetas. Este capítulo describe el árbol `ebbc307`, con esquema SQLite **46**, incluso cuando documentos históricos hablan de versiones anteriores.

## Entrar a la biblioteca

El escaneo comienza con una raíz y una lista de exclusiones. `LibraryScanner` recorre los archivos admitidos mediante el módulo `walk`, omite directorios de trabajo cuyo nombre comienza con `.sustain-` y consulta `MetadataService`. El motor de metadatos usa `lofty` y lectores nativos según el formato. Los episodios descargados de podcasts se excluyen antes de leer etiquetas: pertenecen a otro catálogo, aunque sus archivos estén cerca.

Para un archivo nuevo, las etiquetas dan los valores iniciales. Para uno ya conocido, la huella de tamaño y fecha de modificación permite omitir una lectura de etiquetas innecesaria. Esa huella ahorra trabajo, pero **no demuestra igualdad de contenido**: dos archivos del mismo tamaño y fecha pueden tener bytes distintos.

```mermaid
flowchart LR
    R[Raíz y exclusiones] --> W[Recorrido]
    W --> K{¿Conocido y sin cambios?}
    K -->|sí| U[Observación unchanged]
    K -->|no| M[Leer metadatos iniciales]
    U --> C[Reconciliar con catálogo existente]
    M --> C
    C --> S[Persistir y recargar SQLite]
    S --> V[Actualizar catálogo y vistas]
```

`run_library_scan_task` combina el resultado con las pistas existentes. Las observaciones del escáner no sustituyen libremente los valores canónicos editados en SQLite. Después de persistir se recarga la verdad de la base para conservar también ediciones y reproducciones ocurridas durante el escaneo. Si se cancela, puede conservarse el trabajo ya completado. Un problema de acceso a la raíz no debe interpretarse automáticamente como «todas las canciones fueron borradas».

### Identidad y rutas

`TrackId` es un identificador positivo, independiente del título, del orden de la tabla y de la ruta. `TrackLocation` une una ruta con su disponibilidad (`Available` o `Missing`). La ruta relativa se guarda como BLOB en SQLite porque los nombres de archivo en Linux pueden contener bytes que no son UTF-8; convertirlos a texto con reemplazos perdería información.

El modelo `Track` conserva metadatos, casilla `checked`, valoración y `PlayStatistics`. No guarda un SHA-256 canónico del audio: escribir una carátula cambia el hash del archivo sin cambiar la grabación. Las operaciones que necesitan comprobar bytes calculan o validan sus propias huellas; la sincronización mantiene una caché derivada ligada al estado completo del archivo.

## SQLite: qué vive dónde

| Familia | Información conservada |
|---|---|
| `tracks` | Ruta, etiquetas canónicas, valoración, contadores, fechas y observaciones del archivo |
| `playlists`, `playlist_entries`, `playlist_folders` | Listas, miembros ordenados y árbol de carpetas |
| `smart_playlists`, `smart_playlist_rules` | Criterio, reglas, límite y selección de inteligentes |
| `smart_playlist_frozen_tracks` | Miembros y orden de una selección congelada |
| `track_analysis`, `track_online_status` | Resultados o intentos de análisis y consultas, con versiones |
| `track_synced_lyrics` | Líneas sincronizadas y procedencia |
| Tablas de opciones, álbumes, podcasts e historial | Ajustes específicos y catálogos complementarios |
| Tablas de dispositivos y sincronización | Selecciones, manifiestos y preparación incremental |
| Cola de salida (*outbox*) de etiquetas | Intenciones pendientes de reflejar cambios de la base en archivos |

Es un mapa de familias, no el DDL completo. `schema.rs` contiene el esquema inicial y los pasos SQL posteriores; `migrations.rs` fija el orden hasta `CURRENT_SCHEMA_VERSION = 46`. Leer solo el primer `CREATE TABLE tracks` deja fuera campos añadidos después.

Las migraciones se aplican en transacciones y avanzan `PRAGMA user_version`. Un fallo debe revertir su paso. Una base más nueva que el programa se rechaza; una base sin versión pero con tablas existentes tampoco se trata como una biblioteca vacía. La política es agregar pasos conservando los ya publicados. Tener un respaldo no vuelve aceptable reescribir a escondidas la historia de migraciones.

Artista, álbum, artista del álbum, compositor y género son atributos de las pistas; las vistas agrupan el catálogo. No existe una tabla maestra de artistas con un id universal para cada nombre. Las claves de orden y normalización ayudan a comparar y presentar variantes; la valoración de álbum tiene su propia representación en `album_rating.rs`.

## Carátulas y letras

Las carátulas no son solo otro texto en `tracks`. `sustain-artwork` normaliza imágenes y maneja contenido identificado por hash. El catálogo registra si el escáner observó una imagen incrustada; los planificadores usan esa observación para evitar descargas innecesarias. Hay cachés y archivos auxiliares externos a SQLite, incluidos los que usa la cola de salida (*outbox*) de etiquetas. Por eso, respaldar únicamente el `.sqlite` no conserva automáticamente todos esos archivos.

Las letras simples forman parte de los metadatos; `SyncedLyrics` representa líneas con tiempos y el almacén las persiste junto con su fuente. El módulo remoto consulta LRClib. Texto disponible, correspondencia correcta y sincronización audible son tres cosas distintas: una respuesta del proveedor no garantiza las otras dos.

## Duplicados: dos herramientas, dos criterios

Buscar duplicados, consolidar registros y revisar una carpeta de entrada no son la misma operación. El dominio ofrece agrupación y un plan de consolidación con elección de audio, etiquetas, imagen y valoración. Reescribe las referencias de las listas hacia el superviviente y conserva la información de escucha conforme a las reglas del plan. El runtime coordina los archivos y el diario de recuperación.

Un detalle poco intuitivo: `DuplicateAudioQuality` deriva el orden de sus campos. Compara primero `bitrate_kbps` y después `lossless` como desempate. La prueba `highest_quality_audio_prefers_bitrate_then_lossless_on_tie` lo exige. Por tanto, describir toda la aplicación con «siempre gana FLAC» sería incorrecto; además, tú puedes cambiar la elección propuesta.

La carpeta de entrada usa otra comparación. `incoming::same_song` requiere coincidencia de artistas normalizados, variantes del título y duración con tolerancia de **6 segundos**. Un comentario antiguo todavía menciona tres; la constante y la implementación vigentes dicen seis. No usa huella acústica como requisito de esa correspondencia. Esta simplificación puede confundir versiones en vivo o remasterizaciones: quitar paréntesis del título facilita encontrar candidatas, pero no demuestra identidad musical.

Su función `quality` compara lexicográficamente:

```text
(sin_pérdida_estimado, bits, frecuencia, kbps, extensión_es_m4a)
```

La estimación usa la extensión, M4A con más de 500 kbps o profundidad mayor de 16 bits. En fuentes estimadas sin pérdida, los valores faltantes se sustituyen por 16 bits y 44 100 Hz; en las demás, bits y frecuencia valen cero. Son heurísticas, no una certificación del códec ni de la procedencia. Una prueba espectral auxiliar busca caídas de al menos 18 dB entre bandas vecinas de alta frecuencia durante el primer minuto; tampoco puede certificar un máster original.

## Canciones nuevas y una excepción que debe verse

`analyze_incoming_with_exclusions` clasifica las pistas en nuevas, mejores, iguales o peores, ilegibles, versiones de video y repetidas dentro de la entrada. `copy_incoming` crea el destino de forma exclusiva, sincroniza y compara todos los bytes; no sobrescribe un destino existente. La ventana presenta las propuestas: las nuevas se copian y las mejores pasan por un archivo preparado y el mecanismo de reemplazo conservando el id. Los descartes de esa revisión permanecen en la entrada.

La vigilancia combina eventos de archivos con una revisión de firma cada **60 segundos**, porque los cambios hechos por otra computadora en un recurso de red pueden no emitir eventos locales.

Hay una excepción relevante en esta instantánea privada: antes de presentar resultados, la ventana llama a `remove_duplicates_already_backed_up`. Para una candidata `NotBetter`, verifica que la pista correspondiente exista en la biblioteca y que **biblioteca y respaldo** sean iguales byte a byte; entonces puede quitar el archivo de entrada. No compara necesariamente ese archivo de entrada con los otros dos. Es un comportamiento implementado, no una promesa de limpieza conservadora del producto público. La política pública exige confirmación explícita para limpiar la entrada; documentar el hallazgo no modifica ni valida ese flujo. Ninguna instrucción de este capítulo invita a ejecutarlo sobre música real.

## Ejemplo: cambiar el archivo sin perder la canción

La biblioteca ficticia contiene el id 17, «Faro de papel» de «Órbita de cartón», MP3 de 128 kbps, cuatro estrellas y veinte reproducciones. Llega un FLAC con igual título, artista y duración. La carpeta de entrada lo propone como mejor según su heurística, pero eso todavía no autoriza reemplazarlo.

Tras revisar, la operación prepara la copia y sustituye el archivo mediante la ruta de reemplazo del runtime. El id 17 conserva las referencias de listas y las estadísticas. Si el archivo original simplemente se movió fuera de la aplicación, se usa la reubicación de pista faltante: se valida el candidato y se cambia la localización del registro existente. Borrar la fila y escanear de nuevo produciría otra identidad y perdería asociaciones.

Este ejemplo ilustra el flujo; sus números no son una transcripción de una biblioteca real. Copiar bytes correctamente tampoco demuestra que el audio decodifique completo o sea la versión buscada.

## Varias bibliotecas y modo de solo lectura de archivos

El selector permite elegir una base al arrancar; `--database` y `--config` hacen explícitos sus destinos y `--local-scope` sirve para ensayos aislados. Cada base representa una biblioteca, no una pestaña sobre un único catálogo global. Conviene revisar también preferencias y cachés al cambiar de biblioteca.

`--no-tocar-archivos` y la variable equivalente del arranque inhiben las escrituras normales de etiquetas y las operaciones de organización protegidas. Las ediciones siguen guardándose en SQLite. Este modo no vuelve la base de solo lectura ni constituye una caja de aislamiento para cualquier función auxiliar; la excepción de limpieza descrita arriba requiere revisión por separado.

Usar etiquetas como autoridad ahorraría una base al inicio, pero no permitiría estas garantías. Una alternativa más realista es exportar XML para intercambio y conservar SQLite como estado propio. El XML de biblioteca incluye ids, estrellas escaladas, contadores, fechas y miembros de listas, pero no equivale a un respaldo completo del programa.

## Pruebas, evidencia y límites

La matriz sintética de `migration_regression_tests.rs` recorre versiones hasta la constante actual, verifica integridad, claves foráneas, conservación e idempotencia, y cuenta además con una referencia independiente del esquema original 0.10.2. Los comentarios históricos que dicen «42» no cambian el rango del bucle actual. Las pruebas de metadatos y escaneo cubren huellas, exclusiones, cancelación y valores iniciales. Las pruebas de entrada cubren clasificación y copia sin sobrescritura.

Estas pruebas no demuestran la supervivencia ante cualquier corte eléctrico, la calidad audible ni la restauración de una biblioteca real. Antes de intervenir una colección, el respaldo debe incluir una base consistente, la música y los archivos auxiliares necesarios; su restauración se ensaya en una copia. Con WAL activo, copiar a ciegas solo el archivo principal mientras hay escrituras no asegura una instantánea coherente. El capítulo de [respaldos](15-respaldos.md) desarrolla esa operación.

## Referencias al código

- `crates/metadata/src/{scan,walk,read,exclusions}.rs`: `LibraryScanner`, recorrido y exclusiones.
- `crates/app_runtime/src/library_scan.rs`: `run_library_scan_task`, reconciliación y persistencia.
- `crates/domain/src/{track,id,metadata,album_rating,synced_lyrics}.rs`: modelo y agrupación.
- `crates/library_store/src/{schema,migrations,migration_regression_tests}.rs`: esquema y garantías comprobadas.
- `crates/library_store/src/sqlite/{tracks,tag_mirror,synced_lyrics}.rs`: persistencia específica.
- `crates/app_runtime/src/{metadata_writer,library_mutation,duplicate_consolidation,incoming}.rs`: outbox, reubicación y reemplazos.
- `crates/domain/src/duplicate_consolidation.rs`: `DuplicateAudioQuality` y plan de consolidación.
- `crates/ui_gtk/src/{incoming_dialog,library_picker}.rs` y `crates/app/src/main.rs`: revisión, selección y arranque.
