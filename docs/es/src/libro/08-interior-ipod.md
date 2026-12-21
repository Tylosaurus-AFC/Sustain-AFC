# Dentro del iPod: archivos, índices y firmas

Copiar una canción a un iPod como si fuera una memoria USB no basta para que aparezca en su menú. El firmware consulta un catálogo: ahí encuentra el título, la ubicación física, las listas y los contadores. Las carátulas viven en otro índice; algunos modelos exigen además firmas y bases auxiliares. El archivo musical es la mercancía; estas estructuras son el inventario del almacén.

Sustain-AFC separa el formato de la transferencia. `crates/ipod` recibe `IpodLibrary`, `IpodTrack` e `IpodPlaylist` y produce bytes; `crates/device_sync` decide qué copiar y cómo publicarlo; `crates/app_runtime` prepara conversiones e importa estadísticas. Los tipos de entrada no son objetos GTK ni conexiones a tu biblioteca.

## Tres familias de catálogos

| Motor | Catálogo publicado | Estadísticas de retorno | Firma |
|---|---|---|---|
| Classic; perfiles anteriores compatibles | `iPod_Control/iTunes/iTunesDB` | `Play Counts`, ligado al orden del catálogo | hash58 en Classic y nano 3G/4G; ninguna en los perfiles anteriores |
| nano 6G/7G | `iTunesCDB`, bases en `iTunes Library.itlp`, `iTunesDB` vacía | `Dynamic.itdb` | HashAB en CDB y `Locations.itdb.cbk` |
| shuffle 3G/4G | `iTunesSD` | `iTunesStats`; `iTunesPState` es estado auxiliar | Sin firma |

Esta tabla describe rutas del código, no certifica todos esos aparatos. El nano 5G no tiene perfil de sincronización musical en `Family`; el shuffle 1G/2G tampoco tiene escritor integrado, aunque el lector de estadísticas admite un formato antiguo. Leer un formato y poder producirlo de manera segura son capacidades distintas. Consulta la [matriz de compatibilidad](../compatibilidad.md) para ver la evidencia por generación.

## iTunesDB: un árbol de registros

Cada registro comienza con una etiqueta de cuatro bytes y longitudes. Los enteros ordinarios son little-endian y los textos de metadatos UTF-16LE; las reglas inteligentes tienen una excepción deliberada en big-endian. No conviene interpretar el archivo como una sola estructura C: las cabeceras y los hijos tienen tamaños diferentes.

```mermaid
flowchart TD
    root["mhbd: biblioteca"] --> songs["mhsd 1 / mhlt: pistas"]
    songs --> track["mhit: id, duración, contadores, opciones"]
    track --> text["mhod: título, ruta, artista, álbum…"]
    root --> lists["mhsd 3 y 2 / mhlp: listas"]
    lists --> playlist["mhyp: identidad y ajustes"]
    playlist --> members["mhip: miembros / mhod 100: posición"]
    playlist --> rules["mhod 50 y 51: preferencias y reglas"]
    root --> albums["mhsd 4: álbumes"]
    root --> artists["mhsd 8: artistas"]
    root --> genius["mhsd 9 opcional: identificador Genius"]
```

`itunesdb::write` escribe versión de catálogo `0x30`, las secciones de pistas, listas en dos representaciones, álbumes, artistas y secciones vacías 6, 10 y 5. La sección 9 se añade cuando hay datos Genius. La lista maestra va primero y contiene los índices de navegación y tablas de salto preparados por `sort.rs`.

Un `mhod` no significa siempre «cadena». El tipo 1 de una pista es el título, el 2 su ruta y el 3 su álbum; en listas aparecen además miembros, preferencias e índices. Las listas inteligentes usan MHOD 50 para ajustes y 51 para reglas `SLst`. `device_sync::ipod_library::smart_rules` traduce solo reglas que conoce: si alguna carece de equivalente, envía una lista fija con sus miembros resueltos. Así se conserva una selección reproducible sin prometer que el firmware evalúe una regla desconocida.

Las rutas del catálogo usan separadores `:`, por ejemplo `:iPod_Control:Music:F01:S000001.mp3`; en disco son directorios Linux ordinarios. Los identificadores de registro de pista empiezan en 52 y dependen del orden; el `dbid` persistente sale del identificador local de la canción. No son intercambiables. En listas, `persistent_id` toma los primeros ocho bytes little-endian de SHA-256 sobre componentes separados por cero y convierte cero a uno. Incluye el dispositivo, el nombre y el número de aparición para distinguir listas homónimas; cambiar el nombre puede cambiar su id. Las entidades auxiliares del nano usan otra derivación, `nano::stable_pid`, basada en SHA-1: tampoco deben confundirse con ids de pista.

## Firmar sin confundir firma y autorización

hash58 es un HMAC-SHA1 del archivo normalizado. Su clave se deriva de ocho bytes del FireWire GUID: se calcula el mínimo común múltiplo de cada pareja de bytes, se aplica la S-box AES y su inversa, y se obtiene SHA-1 de una semilla de 18 bytes seguida de los 16 bytes mezclados. Para calcular la firma se selecciona esquema 1 en `mhbd+0x30`, se ponen a cero el id de base `0x18..0x20`, los bytes `0x32..0x46` y el espacio de firma `0x58..0x6c`; luego se restauran los campos y se escribe el resultado. `hash58.rs` genera las S-boxes desde su definición, en vez de copiar tablas.

La firma prueba la relación esperada entre catálogo y aparato; no cifra la música y no autoriza juegos ni contenido protegido. Una firma incorrecta puede hacer que el firmware muestre una biblioteca vacía aunque los archivos sigan en disco.

`compress_and_sign_hashab` conserva la cabecera `mhbd`, comprime el cuerpo con zlib nivel 1, actualiza la longitud y marca `+0xA8=1`. Selecciona esquema 3 y calcula SHA-1 con id de base, hash58, hash72 y HashAB a cero. El resultado entra en `sustain_hashab::sign`, junto con el GUID, y vuelve como 57 bytes para `+0xAB`. La envoltura (*wrapper*) usa 23 bytes constantes como entrada aleatoria según la implementación de referencia.

El nano necesita también `Locations.itdb.cbk`. `nano::locations_cbk` divide `Locations.itdb` en bloques de 1 KiB, concatena sus SHA-1 y calcula otro SHA-1 de esa concatenación. El archivo contiene, en este orden, firma HashAB de 57 bytes, resumen (*digest*) final de 20 bytes y resumen de 20 bytes por bloque. Para 2,500 bytes ficticios hay tres bloques: el CBK ocupa `57 + 20 + 3×20 = 137` bytes. No es una firma por canción.

## Las bases del nano

`nano::databases` proyecta la biblioteca a estas piezas:

| Archivo | Contenido principal |
|---|---|
| `Library.itdb` | `item`, álbumes, artistas, contenedores/listas y relaciones de navegación |
| `Locations.itdb` | Ubicaciones físicas, extensiones, tamaños y tipos de archivo |
| `Locations.itdb.cbk` | Libro de sumas firmado de las ubicaciones |
| `Dynamic.itdb` | Contadores, fechas, valoración y marcadores de las pistas |
| `Extras.itdb` | Tablas auxiliares de capítulos y letras |
| `Genius.itdb` | Configuración, metadatos y similitudes Genius |

Las bases se construyen fuera del dispositivo, se cierran y se convierten a bytes antes de publicarlas. `iTunesCDB` es la autoridad de catálogo del diseño; mantener a la vez una `iTunesDB` poblada introduciría otra descripción discrepante, por eso se publica vacía. Las fechas de estas bases usan la época Core Data de 2001; `Play Counts` usa época Mac de 1904 y hora local. Sustituir una por otra sin conversión desplaza décadas el historial.

## iTunesSD: el shuffle va por su cuenta

`shuffle::write_itunes_sd` genera cabecera `bdhs` de 64 bytes, tabla `hths` con desplazamientos y un registro `rths` de `0x174` bytes por pista, seguido de tabla `hphs` y registros de listas `lphs`. Todo va en little-endian, sin hash58 ni HashAB. La lista maestra usa id cero; las otras contienen posiciones en la tabla.

Cada pista lleva ruta absoluta respecto de la raíz del volumen, formato, recortes, marcador, banderas de aleatorio/recuerdo, ids de álbum/artista e id VoiceOver. La ruta dispone de 256 bytes: una de 256 o más no cabe y se excluye; también se excluyen registros de video. El ajuste manual de volumen está en dB enteros; el Sound Check aplicado a las muestras no se vuelve a sumar en ese campo. Los WAV de nombres hablados están fuera del catálogo, en `Speakable/Tracks` y `Speakable/Playlists`.

El firmware no consulta una `iTunesDB` musical como catálogo de reproducción del shuffle. El lector puede utilizar una base auxiliar preexistente para emparejar metadatos y distinguir generaciones de estadísticas; eso no convierte esa base en el índice que reproduce el aparato.

## Carátulas: índice y píxeles separados

`ArtworkDB` contiene referencias a imágenes y sus formatos, rutas, desplazamientos y tamaños. Los píxeles se almacenan en `F<formato>_<n>.ithmb`, normalmente RGB565 little-endian con el ancho de fila definido por el perfil. No son JPEG renombrados. Un árbol típico pasa por `mhod 2 → mhni → mhod 3`, hasta el nombre del archivo de píxeles.

`CoverSet`, `artwork::shards` y `database_with_mixes` mantienen iguales los ids de imagen del catálogo y de ArtworkDB. Los perfiles con imágenes compartidas pueden reutilizar una portada para varias pistas. Los antiguos conservan una identidad por pista aunque compartan los píxeles. Sustain limita cada fragmento a 32 MiB porque lo genera en memoria. En Classic, F1061 es 55×55 con filas de 112 bytes; redondearlo a 56×56 deforma la imagen. Nano 6G y 7G tienen conjuntos distintos; el 7G añade el registro auxiliar MHAF.

Por ejemplo, dos canciones ficticias de «Órbita de Papel» pueden compartir portada. El código no guarda dos JPEG: prepara cada tamaño del perfil, asigna ids y escribe índices y bloques. Una carátula válida en el PC todavía puede fallar por geometría o enlace de ids en el firmware.

## Qué proviene de terceros

El núcleo original de `ipod` es código propio de Sustain, GPL-3.0-or-later, escrito con formatos documentados por terceros. `crates/ipod/PROVENANCE.md` registra la consulta de libgpod 0.8.3, revisión `7982c5554f78dde47fd006afbeff659201d6db3d`: formato, perfiles y carátulas. libgpod usa LGPL-2.1-or-later y su archivo hash58 BSD-3-Clause. Consultarlo no significa que se use su escritor en producción. De hecho, se evitó reescribir la biblioteca mediante libgpod por la pérdida observada de reglas inteligentes anidadas.

Las ampliaciones necesitan una precisión: la afirmación histórica del encabezado de PROVENANCE, «sin traducciones», describe el núcleo inicial. `nano.rs` sí declara una traducción de las bases SQLite de iOpenPod bajo GPL; las ampliaciones de carátulas consultan su revisión `a03fa8d44f1d90c7281723aa54321c08608937fe`. El formato del shuffle cita también el proyecto libre iPod-Shuffle-4g. No hay que atribuir toda la ingeniería inversa al proyecto.

HashAB es **código C incluido localmente (*vendorizado*)**, compilado por `crates/hashab/build.rs`, y la envoltura Rust contiene una frontera FFI con `unsafe` explícito. La fuente declarada es Dylan Staley, [dstaley/hashab](https://github.com/dstaley/hashab); su `LICENSE` conserva la [Unlicense](https://unlicense.org/). Además, `vendor/hashab/edonr.c` conserva un aviso permisivo propio de Aleksey Kravchenko. Deben conservarse ambos textos: reducir toda la carpeta a «sin derechos ni avisos» sería incorrecto. La copia local no fija en un manifiesto una revisión original (*upstream*) exacta; queda como carencia de trazabilidad, no como evidencia de una licencia distinta. La GPL de la envoltura no borra esos avisos ni otorga derechos sobre juegos, firmware o música.

## Evidencia y límites

El archivo de prueba vacío generado por libgpod permite una prueba de respuesta conocida de hash58 independiente del escritor propio. PROVENANCE registra además catálogos sintéticos de 0, 1, 4 y 500 pistas leídos por libgpod y carátulas de Classic/video decodificadas con colores y geometría esperados: son validaciones estructurales, no ensayos de escucha ni certificación de generaciones.

Los registros del 2 de diciembre de 2026 documentan sincronización real y lectura de estadísticas en Classic 7G, nano 6G y shuffle 4G. Las listas Genius guardadas en Classic y nano el 3 de diciembre añaden evidencia de funcionamiento de esa ruta concreta. No prueban automáticamente fotos, todos los formatos, todas las listas ni los demás modelos. El lector `read_contents` tampoco es un editor conservador de todos los campos desconocidos de una base ajena: reconstruir un catálogo exige controlar qué se pierde y contar con respaldo.

Referencias de implementación: `crates/ipod/src/{itunesdb,model,hash58,nano,shuffle,artwork,profile,sort}.rs` (`write`, `read_contents`, `read_play_counts`, `locations_cbk`, `write_itunes_sd`); `crates/hashab/src/lib.rs` (`sign`), `crates/hashab/vendor/hashab/{LICENSE,edonr.c}`; `crates/device_sync/src/ipod_library.rs` (`identify`, `library`, `persistent_id`, `write_catalogue`). Los registros internos de formatos, otros iPods y pruebas Genius son fuentes de esta reconstrucción; no se publica su contenido personal.
