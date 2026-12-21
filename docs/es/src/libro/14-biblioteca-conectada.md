# Una biblioteca local que puede conversar con el exterior

Conservar archivos y estadísticas localmente no exige aislar el reproductor. Sustain-AFC puede registrar escuchas en Last.fm, compartir archivos en la red, responder a controles multimedia y enviar audio a un receptor Cast. Cada conexión tiene un contrato diferente. Un catálogo de Spotify no es un reproductor; D-Bus no es una red de música; descubrir un televisor no demuestra que ya esté sonando.

Las integraciones siguientes son opcionales. Su ausencia no debe convertir la biblioteca local en una pantalla de inicio de sesión permanente. Los servicios externos cambian, y las pruebas locales solo validan el código y los mensajes que realmente se ejercitaron.

## Last.fm: enviar eventos, no solamente contadores

Una cifra como «reproducida siete veces» no basta para scrobbling. Se necesitan eventos con identidad de pista, fecha, origen y cantidad pendiente. La biblioteca conserva esas escuchas en SQLite; el trabajador de `crates/app_runtime/src/lastfm.rs` se encarga de red y secretos, fuera de GTK.

La autorización utiliza el token de Last.fm y su intercambio por sesión. El código conserva las credenciales mediante archivo temporal, permisos Unix `0600`, sincronización y publicación atómica. Son credenciales locales: no deben agregarse a ejemplos, informes públicos ni respaldos compartidos sin protección. DAAP usa otro almacén de secretos y no debe confundirse con este archivo.

El envío «reproduciendo ahora» es separado del scrobble confirmado. Las opciones permiten habilitar la integración y omitir escuchas cuando la aplicación o la salida del sistema están silenciadas; se consulta PipeWire mediante `wpctl` y se dispone de una reserva con `pactl`. No hace falta publicar el cuerpo HTTP para mostrar un error de red. La sesión inválida —código 9— solicita reconexión; un fallo al obtener un nombre de usuario informativo no bloquea por sí mismo las escuchas.

```mermaid
flowchart LR
    A[Escucha local válida] --> C[Evento persistente SQLite]
    B[Contadores nuevos importados del iPod] --> C
    C --> D[Cola pending]
    D --> E[Trabajador con sesión Last.fm]
    E --> F{Respuesta individual}
    F -->|Aceptado| G[Incrementar prefijo enviado]
    F -->|Rechazo permanente| H[Marcar rejected]
    F -->|Error temporal| D
```

La cola funciona sin conexión. El trabajador vuelve a revisar órdenes y estado aproximadamente cada dos segundos, y aplica espera exponencial tras fallos. El código calcula `(5 << min(fallos,9))` segundos, con techo declarado de 3600; la saturación efectiva de esa expresión es 2560 segundos. Al despertar explícitamente se permite reintentar. La persistencia evita perder pendientes al cerrar la aplicación.

`pending_scrobbles` excluye fechas futuras y marca como expirados los eventos pendientes anteriores a 14 días. El historial local no se borra porque haya vencido su ventana de envío. `track_parameters` requiere artista y título no vacíos; sin ellos el evento se marca rechazado en lugar de fabricar metadatos. Las notas de voz se excluyen expresamente también si ya estaban en la cola.

Los lotes contienen como máximo 50 entradas. Si el iPod informa varias reproducciones agrupadas, se envía **una repetición de ese evento por lote**. La cantidad persistente representa el prefijo ya aceptado; así no se reenvían huecos después de una respuesta parcial. Las fechas se separan por un segundo mediante `timestamp − (remaining−1)`. Es una representación técnica para evitar duplicados de Last.fm, no la recuperación de la hora real de cada escucha.

`finish_scrobble` incrementa la cantidad enviada solo cuando corresponde. Los códigos individuales 1–3 se tratan como rechazo permanente; otros errores conservan la posibilidad de reintento. Una cola anterior puede importarse en modo de lectura y con marca de importación única; no se modifica el archivo legado.

### Escuchas desde el iPod

Los motores Classic, nano y shuffle leen sus formatos de estadísticas, traducen identificadores a pistas de biblioteca y descuentan lo que ya importaron. El detalle de recibos y recuperación está en [sincronización](09-sincronizacion.md). El objetivo es que reconectar el mismo aparato no vuelva a sumar ni a enviar las mismas escuchas.

No todos los modelos registran lo mismo. Si una estadística agrupada no tiene hora fiable, se emplea una estimación documentada; la base no contiene una cronología inventada de todas las reproducciones. El proceso conserva la distinción entre un salto y una escucha. Las marcas por dispositivo y el contador enviado a Last.fm son defensas diferentes: una evita reimportar; la otra evita reenviar.

Ejemplo ficticio: «Niebla de cobre», de «Trío Horizonte», obtiene tres escuchas nuevas en el aparato. Se importa un evento con cantidad tres. Last.fm acepta una; quedan dos. Sin conexión, ambas sobreviven al cierre. Reconectar el iPod no crea otras tres. El siguiente envío continúa donde quedó la cola. Si el evento ya supera la antigüedad admitida, expira para red sin restar reproducciones de la biblioteca.

## DAAP: prestar los archivos de la biblioteca

Preferencias → Compartir permite habilitar la publicación, elegir nombre y compartir toda la biblioteca o listas seleccionadas. Las listas inteligentes se resuelven a sus miembros actuales. El servidor se inicia al aplicar la configuración; no presupone que toda biblioteca deba estar anunciándose.

`SharingServer` escucha en TCP 3689 y utiliza Avahi para anunciar `_daap._tcp`. Expone el catálogo en DMAP y sirve los **archivos originales**, con peticiones HTTP `Range` para buscar dentro de una pista. El cliente necesita los decodificadores correspondientes: DAAP no convierte automáticamente ALAC o FLAC a otro formato ni proporciona DRM.

La contraseña se conserva en Secret Service mediante `secret-tool`, enviada por entrada estándar y no como argumento visible o valor de TOML. Esta protección de almacenamiento no convierte HTTP en transporte cifrado; el servidor utiliza autenticación Basic. La función está pensada para una red local de confianza, no para publicar el puerto en Internet. Los permisos de red y las condiciones de la biblioteca compartida siguen siendo tus decisiones.

La implementación limita el catálogo a archivos admitidos dentro de la raíz configurada y maneja rutas y rangos; no expone una operación de escritura en etiquetas o estadísticas. No envía carátulas por DAAP. Al cambiar el catálogo local se actualiza su instantánea; algunos clientes necesitan reconectar para recargarla.

Un proceso de publicación Avahi huérfano podía seguir anunciando una biblioteca después de morir la aplicación. La corrección `a505081` ata su ciclo de vida a una tubería vigilada: al cerrarse por fin normal o muerte del proceso, el guardián termina al publicador. Es un arreglo de ciclo de vida, no una prueba nueva de interoperabilidad con todos los clientes.

DAAP no implementa Home Sharing ni el protocolo Apple Remote. Ambos nombres de iTunes describen servicios diferentes que no se obtienen por compartir el mismo puerto o por mostrar una biblioteca en red.

## MPRIS y D-Bus: controles para el escritorio

`crates/desktop/src/mpris.rs` publica el objeto `/org/mpris/MediaPlayer2` bajo `org.mpris.MediaPlayer2.sustain`. MPRIS 2.2 define transporte, posición, volumen, aleatorio/repetición y metadatos. `TrackList` permite consultar la cola y navegar, con edición no habilitada; `Playlists` expone y activa listas. Publicar una propiedad y recibir una orden usan mensajes separados, y las actualizaciones deben informar al escritorio mediante señales.

La extensión opcional `org.mpris.MediaPlayer2.Ratings` acepta valoraciones finitas entre 0 y 1 y las traduce a estrellas. Que exista la extensión no significa que un teléfono muestre un botón de cinco estrellas. `SetPosition` valida el identificador de pista para no aplicar una posición de la canción anterior a la siguiente.

Los cambios `d6ae379` y `3a9be61` agregaron publicación de letra/URI y la extensión Genius de la pista actual. `CanStart` y `Start` reciben el identificador MPRIS y consultan al runtime, que valida que siga correspondiendo a la pista actual. No es una llamada arbitraria que transforme cualquier ruta de archivo en lista. El nombre actual de la extensión está en `GeniusInterface`; sus parámetros forman un contrato adicional al estándar MPRIS.

Comprobación local, sin identificar ningún equipo de la casa:

```bash
playerctl --player=sustain status
playerctl --player=sustain play-pause
playerctl --player=sustain position 10+
```

Para manejar la computadora desde un teléfono puedes usar una integración externa que traduzca esos controles, como KDE Connect o GSConnect. El emparejamiento y la red pertenecen a esa integración. MPRIS vive en el bus de sesión; no instala por sí solo un servidor remoto de audio ni garantiza compatibilidad con la app Remote de Apple.

## Chromecast: el receptor pide el audio a la computadora

El crate `crates/chromecast` implementa descubrimiento `_googlecast._tcp.local.`, protocolo Cast, cliente, servidor HTTP efímero, preparación de medios y adaptador `PlaybackService`. El descubrimiento usa mDNS, reúne identidad, nombre y modelo, y prefiere IPv4 cuando está disponible; el puerto habitual del control es 8009.

Al elegir un receptor se establece control Cast por TLS y se inicia un servidor HTTP local con puerto efímero. La aplicación indica al receptor la URL del audio y el receptor se conecta de vuelta a la computadora. Por tanto, ver el aparato en el selector no demuestra que esa conexión inversa sea posible. El aislamiento Wi-Fi y los cortafuegos pueden permitir descubrirlo y bloquear el audio.

`LocalMediaServer` solo ofrece la pista activa y su carátula mediante un token por pista, con rangos HTTP. Cambiar la pista invalida la referencia anterior. Es una restricción de alcance, no una afirmación de cifrado del flujo: el audio se sirve por HTTP en la red local. El servidor existe mientras la sesión está activa.

`prepare_media` admite por extensión MP3, AAC/M4A, FLAC, Ogg/Opus y WAV. La capacidad final depende del receptor. ALAC en MP4/M4A se detecta buscando el átomo en ventanas de cabecera o final y se convierte a un FLAC temporal, primero con GStreamer y como reserva con FFmpeg. Esa detección es una heurística de contenedor, no un analizador (*parser*) completo de todos los MP4. El temporal se conserva mientras hace falta y se retira al liberar `PreparedMedia`.

El adaptador procesa conexión, conversión y cierre en un trabajador para no bloquear GTK; traslada estado y eventos a la aplicación. Las pruebas pueden conectarse a un receptor falso sin TLS mediante una entrada específica de pruebas. Ese receptor no representa todos los comportamientos de un Android TV real.

## YouTube Music: catálogo y resolución de audio

`crates/app_runtime/src/youtube_music.rs` consulta el catálogo público de YouTube Music bajo demanda, analiza filas musicales y elimina duplicados. Usa una petición Innertube sin cookies ni credenciales privadas; dispone de búsqueda de reserva con `yt-dlp`. Las constantes del cliente externo son frágiles y pueden requerir mantenimiento cuando cambie el servicio.

Para reproducir resuelve una URL de **solo audio** con `yt-dlp` y la entrega al sistema de reproducción. No es un SDK oficial de YouTube Music ni una sesión de suscripción Premium. La selección de un resultado, su URL temporal y el archivo descargado son objetos diferentes. La cola permite reproducir y encolar resultados sin convertirlos inmediatamente en pistas locales.

La descarga va a una carpeta de entrada con nombres saneados y destinos únicos. La revisión de nuevas canciones decide después qué incorporar a la biblioteca. Ni el resultado de búsqueda ni la posibilidad técnica de descargar conceden derechos de distribución. Usa contenidos propios o autorizados y respeta las condiciones aplicables del servicio; el libro no ofrece procedimientos para descifrar catálogos protegidos.

## Importar listas de servicios: recuperar la intención

El ayudante existente `herramientas-ipod/lista_streaming.py` lee listas públicas de YouTube y YouTube Music mediante `yt-dlp`, páginas de Spotify y páginas públicas de Apple Music. No equivale a autenticarse en esos servicios ni a reproducir sus archivos oficiales. Los lectores de páginas dependen de su estructura y pueden ver un catálogo parcial; la documentación histórica advertía un límite de unas cien entradas para Spotify y Apple, no una garantía del servicio.

`normalizar` elimina diferencias de mayúsculas, acentos, puntuación, fragmentos entre paréntesis y ciertos créditos de colaboración. `emparejar` busca artista+título normalizados y compara duración: primero ±3 segundos; si no encuentra, admite ±10. Esta segunda tolerancia existe en el código aunque el comentario inicial describa solo ±3. Un remix puede emparejarse mal si perdió el calificativo durante la normalización: el resultado necesita vista previa.

Para faltantes de Spotify y Apple, la búsqueda de reserva consulta ocho candidatos en YouTube, exige duración a ±5 segundos cuando se conoce y prefiere canales Topic y títulos sin indicios de directo, cover o karaoke. Sigue siendo un emparejamiento heurístico. El mismo nombre no demuestra misma masterización, mezcla ni permisos.

El modo de informe devuelve identificadores locales en el orden de origen; la interfaz puede crear o actualizar una lista normal. La escritura directa del ayudante requiere la aplicación cerrada y respaldo de la base. Sus valores por omisión históricos contienen configuración de desarrollo y no son una receta pública: deben proporcionarse explícitamente destinos genéricos o configurados. El adaptador público debe conservar las funciones con configuración revisada, sin exportar ubicaciones privadas.

Ejemplo ficticio: una lista pública «Tarde de lluvia» contiene diez títulos. Ocho coinciden con archivos propios, uno solo coincide a ±10 segundos y otro no está. La lista local se crea con lo reconocido; el caso ambiguo se revisa, y el faltante puede quedar pendiente. El número diez del catálogo no debe convertirse en una promesa de diez pistas obtenidas o reproducibles.

## Qué está probado y qué sigue abierto

| Integración | Evidencia | Pendiente o límite |
|---|---|---|
| Last.fm | Pruebas de firma, estados, lotes y persistencia; registro histórico de envío real | La entrega futura depende de sesión/red/servicio; no garantiza aceptar escuchas antiguas |
| Estadísticas iPod | Importación real registrada el 2 de diciembre en Classic 7G, nano 6G y shuffle 4G | No extrapolar sus fechas/contadores a otras generaciones |
| DAAP | Cliente DMAP de prueba, rangos y pruebas locales; el 2 de diciembre puerto abierto, anuncio y `server-info` 200 | Falta sesión completa desde otro equipo y contraseña con cliente real |
| MPRIS | Pruebas D-Bus aisladas y `playerctl`; control local registrado | Falta recorrido de teléfono; interfaz opcional de estrellas depende del cliente |
| Cast | Pruebas de protocolo/servidor/receptor falso; descubrimiento real mediante Avahi registrado | Falta reproducción, búsqueda de posición y desconexión con Android TV |
| YouTube Music | Analizadores y resolución con entradas de prueba | La revisión más reciente todavía pide búsqueda/reproducción/descarga con el servicio real |
| Listas públicas | Implementación de lectores y emparejamiento | Las páginas pueden cambiar o ser incompletas; validar con un catálogo conocido |

Una prueba de aceptación separa descubrimiento, autenticación, catálogo y reproducción. Para DAAP se carga una pista libre y se busca dentro de ella desde otro cliente. Para Cast se verifica la misma pista y el cierre de la sesión. Para Last.fm se usa una cuenta de prueba autorizada y se compara un evento antes y después. Nunca se publican sesiones, URLs firmadas ni capturas con datos personales para demostrarlo.

Referencias: `crates/app_runtime/src/lastfm.rs` (`Worker::send_batch`, `Retry`, `track_parameters`); `crates/library_store/src/sqlite.rs` (`pending_scrobbles`, `finish_scrobble`); `crates/app_runtime/src/ipod_plays.rs` (importación por motor); `crates/app_runtime/src/sharing.rs` (`SharingServer`, `shared_catalogue`, `store_password`, `tied_command`); `crates/desktop/src/mpris.rs` (`MprisService`, `RatingInterface`, `GeniusInterface`); `crates/chromecast/src/{discovery,media_server,transcode,playback_service}.rs` (`discover_devices`, `LocalMediaServer`, `prepare_media`, `CastPlaybackService`); `crates/app_runtime/src/youtube_music.rs` (`search_youtube_music`, `resolve_youtube_music_stream`, `download_youtube_music_to_incoming`); `herramientas-ipod/lista_streaming.py` (`emparejar`, `buscar_en_youtube`). Evidencia privada consultada: `PRUEBA-DAAP-REMOTO.md`, `DLNA-DAAP.md`, `GENIUS-DBUS.md`, `PLAN.md` y pruebas de `crates/desktop/tests/remoto.rs`; no se publican sus nombres de equipos ni datos de biblioteca.
