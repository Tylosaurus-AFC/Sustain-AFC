# Podcasts, audiolibros, videos y fotos

Una canción, un episodio hablado y el capítulo de un libro pueden usar el mismo códec. Eso no significa que deban comportarse igual. Un podcast necesita suscripción y estado de escucha; un libro, marcador y orden; un video, imagen compatible; una foto, una base independiente de la música. Darles esos comportamientos fue más trabajo que agregar cuatro nombres a un menú.

Aquí se separan los cuatro recorridos. El código está implementado en los alcances indicados; las pruebas de formatos y simulaciones no cierran la validación física del firmware. Para evitar extrapolaciones, consulta también la [matriz por modelo](../compatibilidad.md).

## Podcasts: una suscripción no es una lista de canciones

La implementación divide red y presentación. `crates/metadata_remote/src/podcasts.rs` resuelve las fuentes y analiza feeds; `crates/app_runtime/src/podcasts.rs`, con `PodcastWorker`, ejecuta búsqueda, revisión, descargas y retención fuera del hilo GTK; `crates/library_store/src/podcasts.rs` conserva suscripciones, episodios, progreso y política por aparato.

Un episodio se identifica mediante `(subscription_id, guid)`, no solo por título. Revisar el feed no debe crear otro «Episodio 12» si cambian sus metadatos. El almacenamiento tiene tablas propias; los episodios no se convierten en canciones de la biblioteca ni aparecen en las listas musicales inteligentes. El filtro de listas musicales se corrigió precisamente para que «Agregadas recientemente» no quedara invadida por podcasts.

Las fuentes son RSS con `enclosure`, búsqueda pública de Apple que proporciona un feed y canales o listas de YouTube mediante `yt-dlp`. Encontrar un programa en Apple Podcasts o Spotify no concede acceso al audio exclusivo de esas plataformas. Cuando existe un RSS abierto se utiliza ese RSS; no hay descifrado de exclusivos. YouTube mantiene una política de descarga de **audio**, aunque el video original tenga imagen.

La actualización automática respeta dos minutos iniciales de reposo y después el intervalo configurado. Con intervalo cero se desactiva. Los valores de descarga por suscripción permiten manual, último, tres, cinco o todos (`0, 1, 3, 5, −1`). La retención es otra decisión: `keep_limit = −1` elimina descargas escuchadas; un valor positivo conserva solo ese número de entradas recientes del feed; cero evita esa poda. También existe expiración por días. Esas políticas se aplican a **descargas registradas como propias**, con su raíz almacenada, no a música arbitraria.

`delete_download` verifica que el archivo pertenezca al directorio de descargas admitido. Cambiar el directorio de preferencias no autoriza borrar un archivo externo ni vuelve propio uno señalado manualmente. Las pruebas incluyen rutas externas y fallos de descarga que deben limpiar el indicador de progreso. Desuscribirse y retirar archivos son operaciones con alcance distinto; la interfaz debe mantener visible esa diferencia.

### Escucha, marcador y carátula

`play_podcast_episode` consulta el progreso vigente, crea una cola de episodios y usa el servicio de reproducción existente. Al retomar espera que el medio esté preparado antes de buscar la posición guardada. La política de episodio escuchado usa el 90 % de su duración conocida. La escucha de podcasts no genera scrobble musical en Last.fm; tampoco debe confundirse con el umbral de una canción.

La imagen puede venir de `<itunes:image href>` o `<image><url>`, a nivel de programa o episodio. La corrección del 3 de diciembre separó imagen y audio: primero carátula incrustada; después imagen RSS del episodio; después del programa y finalmente `cover.jpg`. Las imágenes se descargan y normalizan en una caché y no se escriben en las etiquetas del episodio original. Una portada puede agregarse al catálogo de un iPod ya sincronizado sin recopiar el audio.

Ejemplo ficticio: la suscripción «Ciencia en bicicleta» entrega tres episodios. «El sonido del hielo» se escucha hasta 600 de 1800 segundos, se cierra la aplicación y vuelve a 600. Al llegar a 1620 segundos alcanza el 90 %. Si la política conserva los dos más recientes y ese episodio queda tercero, su descarga puede retirarse bajo esa política; su identidad y estado siguen siendo datos del catálogo. Conviene revisar esa opción antes de preparar un viaje sin conexión.

### Del podcast al iPod

| Destino | Representación |
|---|---|
| Classic/nano, audio | Tipo `0x04`, lista y marcas de podcast, recuerdo de posición y exclusión del aleatorio |
| Classic, video | Tipo `0x06`, imagen H.264/AAC y marcas de podcast |
| nano 6G y shuffle | Se extrae solo audio de episodios con video; conservan semántica de podcast y marcador |
| shuffle | Catálogo `iTunesSD`, lista propia y banderas de recuerdo/exclusión; no tiene pantalla de podcasts |

RSS puede ofrecer video: la descarga lo identifica con `ffprobe`, no por la extensión ni el MIME. Una carátula adjunta no cuenta como imagen en movimiento. Si hay video real, el archivo descargado se conserva con extensión `.m4v`; no se recodifica la descarga. La preparación para el dispositivo sí puede convertirlo. Un episodio sin audio falla de forma explícita cuando un modelo necesita extraer audio; no se publica una pista silenciosa fingiendo éxito.

Las políticas por dispositivo permiten no enviar podcasts, enviar todos o enviar una cantidad de recientes. Solo lo descargado y preparado puede copiarse; tener una suscripción no garantiza que haya contenido disponible sin red.

## Audiolibros: continuar donde se dejó el libro

La clasificación inicial reconoce `.m4b` y géneros Audiobook/Audiolibro. Después manda el tipo guardado en `SongOptions`: cambiarlo en Obtener información → Opciones persiste y el reescaneo no lo reemplaza con una lectura nueva de etiquetas.

La vista agrupa por autor y álbum, ordena archivos por disco/pista y utiliza su portada. `read_audiobook_chapters`, en `crates/app_runtime/src/audiobooks.rs`, pide los capítulos a `ffprobe` en segundo plano. `parse_chapters` conserva tiempos fraccionarios válidos, descarta tiempos negativos o no finitos y ordena por inicio. Un archivo sin tabla de capítulos puede seguir siendo un audiolibro: simplemente no ofrece navegación interna por capítulos.

Reproducir un archivo continúa desde su marcador; elegir un capítulo busca su inicio. El backend usa GStreamer y conserva el tono al seleccionar 0.75×, 1×, 1.25×, 1.5× o 2×. Las otras clases de medio vuelven a velocidad normal. La velocidad se aplica en la computadora y **no se exporta** al iPod.

Los libros recuerdan posición, se excluyen del aleatorio y del fundido, y se filtran de Genius por canción y de mezclas exportadas. Esa última precisión importa: un resultado de pruebas del desarrollo no afirmaba haber cambiado el catálogo externo de mezclas locales. La semántica del libro debe revisarse en cada consumidor, no inferirse del icono de su vista.

Classic y nano reciben tipo `0x08` y marcador; shuffle recibe las banderas pertinentes en su catálogo. M4B se reconoce como contenedor MPEG-4 y no se recodifica solo por tener esa extensión. Una fuente protegida no se vuelve reproducible por cambiarle la extensión.

Ejemplo ficticio: «Bitácora del desierto», de «Irene del Viento», tiene un archivo M4B con capítulos a 0, 725.5 y 1490 segundos. El lector presenta esos tres puntos; si el marcador está a 811 segundos, pulsar el archivo retoma allí y pulsar el segundo capítulo busca 725.5. Que esas operaciones funcionen en GStreamer no demuestra que el firmware interprete el capítulo o marcador de la misma manera.

## Videos: la extensión no salva a un perfil incompatible

El dominio distingue video musical, película, programa de televisión, video casero y podcast en video. La sincronización agrega películas y series según las opciones del dispositivo y sus selecciones; las canciones no deben absorberlos solo por compartir una carpeta.

`convert_video_for_ipod_with_cancel` usa una receta para Classic: H.264 Baseline nivel 3.0, hasta 640×480 conservando proporción y dimensiones divisibles por dos, YUV420p, video objetivo 1500 kb/s, máximo 2500 kb/s y búfer de 4000 kb. El audio pasa a AAC-LC 160 kb/s, estéreo, 48 kHz, sin PNS ni Intensity Stereo. `+faststart` sitúa la información de reproducción al principio del contenedor.

Todos los videos de esta ruta pasan por la caché de receta `video-v3-tp`; no se reutiliza un M4V arbitrario solo porque la imagen ya parezca compatible. La ganancia de audio comienza en −3 dB y se mide el pico verdadero decodificado. Se admiten hasta cuatro intentos; debe resultar `< −0.3 dBTP`. Si hay exceso se resta `pico + 0.5 dB`. Un video realmente sin audio es válido en la ruta de video; un fallo de medición no lo convierte en «sin audio».

Esta receta es independiente de la normalización AAC del shuffle, cuyo techo vigente es −1 dBTP. Aplicarle al video el número de otra ruta daría una explicación falsa del código. Nano 6G y shuffle recurren al modo compacto de audio, no muestran imagen. No debe extrapolarse esa limitación del nano 6G a todos los nano: otras generaciones requieren su propia identificación y pruebas.

Ejemplo ficticio: un clip de 1920×1080 y audio multicanal se convierte a una imagen que cabe en 640×480 preservando proporción, con dos canales. La fuente permanece intacta. La copia resultante puede perder detalle, resolución y datos de audio: compatibilidad no significa conservación sin pérdida.

### Un iPod Video 5G es otro caso

El registro privado de rescate del 28 de noviembre describe un aparato identificado tentativamente como 5G/5.5G que quedaba en el logotipo y no enumeraba por USB. El primer intento fue de lectura y no obtuvo disco ni tabla de particiones; el usuario confirmó que tampoco entraba correctamente en modo disco. No se puede atribuir a ese aparato ni sincronización, ni reproducción, ni recuperación exitosa. La receta del Classic no es evidencia física sobre un Video 5G.

## Fotos: otra base de datos, otros píxeles

`crates/ipod/src/photos.rs` construye `Photos/Photo Database` y los `.ithmb` de `Photos/Thumbs`. La estructura sigue los registros documentados por libgpod, pero no enlaza su escritor. Usa `mhfd`, `mhsd`, listas de imágenes, álbumes y archivos, y referencias a miniaturas; no introduce fotos como canciones en `iTunesDB`.

Para Classic se preparan dos formatos RGB565 little-endian: cuadrícula de 64×64 (`F1066`) y pantalla de 320×240 (`F1024`). Cada fragmento (*shard*) tiene un límite de 32 MiB. La biblioteca incluye un álbum maestro y álbumes de subcarpetas. Los identificadores de imagen y álbum comienzan en `0x64`.

La recolección lee archivos de la raíz y de un nivel de subcarpetas, ordenados; las subcarpetas son álbumes. Se pueden seleccionar carpetas concretas. Extensiones candidatas: JPEG, PNG, BMP, GIF, WebP y TIFF; después debe poder decodificarlas el lector de imágenes disponible. No se promete animación por aceptar un GIF. No modifica ni elimina la carpeta de origen.

El punto de integración `write_catalogue`, en `crates/device_sync/src/ipod_library.rs`, llama `write_classic_photos` **solo** si `family.is_classic()` y hay carpeta configurada. Por tanto, tener un nano con pantalla o ver código de `PhotoLibrary` no demuestra envío de fotos al nano. El camino existente prepara tamaños Classic; nano necesita integración y formatos propios antes de declararse compatible.

Las miniaturas se escriben antes de la base de fotos que las referencia. Si no se recolecta ninguna foto, la rutina devuelve éxito sin publicar una base vacía: una selección vacía no prueba que se hayan retirado álbumes antiguos. Es una limitación que debe considerarse al explicar regeneración y recuperación.

```mermaid
flowchart LR
    A[Carpeta de fotos elegida] --> B[Raíz y subcarpetas seleccionadas]
    B --> C[Decodificar imágenes]
    C --> D[RGB565 64x64 y 320x240]
    D --> E[Shards ithmb]
    E --> F[Photo Database con referencias y álbumes]
    F --> G[Validar en pantalla del Classic]
```

## Evidencia por recorrido

| Recorrido | Evidencia disponible | Límite |
|---|---|---|
| RSS, progreso y retención | Pruebas con feeds/archivos sintéticos; rechazos de rutas externas | No garantizan disponibilidad futura de feeds reales |
| Podcast en video | Pruebas de detección, descarga y proyección de tipos; compilación posterior documentada | La primera nota de desarrollo tenía WSL bloqueado; los registros posteriores son los que confirman compilación integrada |
| Portadas de episodios | Pruebas del 3 de diciembre con temporales: prioridades, originales intactos y segunda sincronización sin copias en Classic/nano | Falta comprobar carátulas en pantalla del dispositivo |
| Audiolibros | M4B sintético con capítulos, clasificación/reescaneo, marcadores, bytes Classic, SQLite nano y velocidad medida | No es una sesión de escucha/retoma en un iPod |
| Video Classic 7G | Siete copias recodificadas el 2 de diciembre; picos de −8.6 a −2.9 dBTP | Falta escucha física y comprobación de imagen |
| Fotos Classic | Serialización y sincronización cubiertas por pruebas automáticas | Sin prueba física registrada del álbum en pantalla |
| Video 5G/5.5G del rescate | Observación física de falta de enumeración | No se obtuvo acceso al almacenamiento |

Para probar sin confundir resultados, se usa un episodio propio o libre de audio y otro de video, un M4B sintético con dos capítulos y dos imágenes de prueba en álbumes distintos. Se verifica en la computadora y después en **cada modelo**, con respaldo, expulsión y reconexión. Se anotan menú, reproducción, posición, portada y orden. Si la base está bien y el menú no aparece, el resultado sigue siendo parcial.

Referencias: `crates/metadata_remote/src/podcasts.rs` (`parse_feed`, `subscription_source`); `crates/library_store/src/podcasts.rs` (`PodcastStoreCommand`, `PodcastSubscription`); `crates/app_runtime/src/podcasts.rs` (`PodcastWorker`, `play_podcast_episode`, `podcast_video_duration_from_probe`, `delete_download`); `crates/app_runtime/src/audiobooks.rs` (`read_audiobook_chapters`); `crates/ui_gtk/src/audiobooks.rs` (`collect_books`, `RATES`); `crates/app_runtime/src/ipod_transcode.rs` (`apply_conversion`, `transcode_video_with_cancel`); `crates/device_sync/src/ipod_library.rs` (`collect_classic_photos`, `write_classic_photos`); `crates/ipod/src/photos.rs` (`PhotoLibrary`, `CLASSIC_PHOTO_FORMATS`). Fuentes históricas privadas: `PODCASTS.md`, `IPOD-VIDEO-5G.md`, `PLAN.md` y resultados de audiolibros/podcasts, usados sin publicar bibliotecas ni ubicaciones personales.
