# Anatomía de un gestor musical

Una ventana que muestra canciones parece sencilla hasta que debe seguir respondiendo mientras lee etiquetas, calcula huellas, descarga carátulas y prepara un dispositivo. El problema de arquitectura es repartir ese trabajo sin repartir también la autoridad sobre los datos. ¿Quién decide cuántas veces escuchaste una canción? ¿La tabla de GTK, las etiquetas del MP3 o SQLite?

En Sustain-AFC la biblioteca persistente tiene la última palabra. La interfaz presenta y solicita acciones; el runtime coordina; el dominio define qué significan esas acciones; los servicios realizan el trabajo. Esta separación ya estaba en Sustain. La evolución privada, llamada Sustain300e, amplió esa base para cubrir otras necesidades; Sustain-AFC es su presentación pública.

## Cuatro piezas que se complementan

Rust aporta tipos para representar identificadores, estados y errores, además de reglas de propiedad que obligan a aclarar quién conserva un recurso. Eso ayuda a evitar ciertas condiciones de carrera y accesos inválidos, aunque no demuestra por sí solo que una migración o una lista estén bien diseñadas.

GTK4 es la interfaz nativa de Linux. Sus widgets viven en el hilo de la interfaz. `Rc<RefCell<_>>` permite compartir estado local con mutabilidad controlada, pero no convierte un widget en un objeto utilizable desde cualquier trabajador. GLib entrega eventos y ejecuta consumidores de resultados en su contexto principal.

GStreamer recibe fuentes y controla la decodificación, el reloj, los filtros y la salida de audio. El dominio no conoce `playbin`: habla mediante `PlaybackService`. SQLite conserva canciones, listas, estadísticas, opciones y registros de trabajo pendiente. Los ajustes generales se guardan por separado en TOML mediante `SettingsStore`.

```mermaid
flowchart TD
    UI[GTK: acción del usuario] --> CMD[ApplicationCommand]
    CMD --> RT[ApplicationRuntime]
    RT --> DOM[Reglas del dominio]
    RT --> DB[LibraryStore / SQLite]
    RT --> JOB[Trabajadores: archivos, análisis, red y dispositivos]
    JOB --> RES[Resultados y LibraryChanges]
    RES --> RT
    RT --> NOT[NotificationCenter]
    NOT --> UI
    RT --> PLAY[PlaybackService / GStreamer]
    PLAY --> EVT[PlaybackEvent]
    EVT --> RT
```

Este diagrama muestra el flujo de responsabilidades, no de hilos ni de dependencias Cargo. Una llamada puede ser local; otra prepara una tarea que se ejecutará después.

## Inventario completo del workspace

La referencia de lectura es el árbol `ebbc307`, versión declarada `0.11.0-alpha.1`. Los nombres siguientes son directorios bajo `crates/`, salvo `xtask`. El nombre Cargo suele ser `sustain-` seguido del directorio con guiones; por ejemplo, `app_runtime` corresponde a `sustain-app-runtime`. Hay **28 miembros: 27 crates en `crates/` y `xtask`**.

La comparación se hizo contra `d306c59`, la instantánea inicial privada cuyo código de crates corresponde a Sustain original. «Heredado» significa que el crate existía allí, no que todas sus funciones actuales sean originales. La procedencia pública de Sustain se conserva hasta `b3a41491b0eb2cf8845c718fce49b2284da2032a`.

| Miembro | Responsabilidad | Procedencia del crate |
|---|---|---|
| `analysis` | Decodificación y análisis de audio: sonoridad, tempo, tonalidad y rejilla | Heredado |
| `analysis_bench` | Corpus, datos sintéticos y comparación de resultados de análisis | Heredado |
| `app` | Binario, argumentos, rutas, apertura de servicios y arranque | Heredado |
| `app_runtime` | Coordinación de comandos, biblioteca, tareas y reproducción | Heredado, ampliado |
| `artwork` | Normalización de imágenes y almacenamiento direccionado por contenido | Heredado |
| `cd_import` | Lectura e importación de CD y descripción de sus pistas | Heredado |
| `chromecast` | Descubrimiento y transporte de reproducción Google Cast | Añadido |
| `desktop` | Integración del escritorio y control MPRIS/D-Bus | Heredado, ampliado |
| `device_mtp` | Transporte hacia dispositivos MTP | Heredado |
| `device_sync` | Planificación y ejecución de exportaciones a dispositivos | Heredado, ampliado |
| `domain` | Canciones, ids, reglas, cola, estadísticas y opciones sin widgets | Heredado, ampliado |
| `genius` | Motor propio de recomendaciones y preparación de datos Genius | Añadido |
| `hashab` | Envoltura de la firma HashAB requerida por ciertos iPod | Añadido |
| `dsp` | Primitivas de procesamiento de señales | Heredado |
| `i18n` | gettext, plurales e interpolación traducible | Heredado |
| `ipod` | Modelos, lectura/escritura de bases y formatos del iPod | Heredado, ampliado |
| `ipod_games` | Inspección e instalación controlada de paquetes de juegos | Añadido |
| `library_store` | Contrato de persistencia, SQLite, migraciones y cachés | Heredado, ampliado |
| `metadata` | Lectura/escritura de etiquetas, recorrido y verificación de archivos | Heredado |
| `metadata_remote` | Consultas y correspondencias con proveedores de metadatos | Heredado |
| `pioneer` | Catálogo y análisis exportables para dispositivos Pioneer | Heredado |
| `playback` | Contrato de reproducción y backend GStreamer | Heredado, ampliado |
| `profiler` | Instrumentación de tiempos | Heredado |
| `search` | Normalización y búsqueda sobre la biblioteca | Heredado |
| `settings` | Persistencia TOML de preferencias | Heredado |
| `smart_shuffle` | Índice y selección del modo aleatorio inteligente | Heredado |
| `ui_gtk` | Ventanas, tablas, diálogos y conexión con el runtime | Heredado, ampliado |
| `xtask` | Herramientas de desarrollo, entre ellas traducciones | Heredado |

No hay un crate por cada función visible. Last.fm, podcasts, audiolibros, intercambio XML y la carpeta de entrada son módulos del runtime. Tampoco conviene confundir Smart Shuffle, heredado de Sustain, con el motor Genius añadido después.

### Grafo de dependencias internas

Las flechas van del consumidor a su dependencia. El grafo siguiente sale de las entradas con `path` de los manifiestos e incluye dependencias de desarrollo sin repetir aristas. No muestra bibliotecas externas ni llamadas a programas auxiliares. Los nodos aislados también son miembros del espacio de trabajo.

```mermaid
flowchart LR
    analysis
    analysis --> domain
    analysis --> dsp
    analysis_bench
    analysis_bench --> analysis
    analysis_bench --> domain
    app
    app --> app_runtime
    app --> cd_import
    app --> i18n
    app --> library_store
    app --> metadata
    app --> metadata_remote
    app --> playback
    app --> profiler
    app --> settings
    app --> ui_gtk
    app_runtime
    app_runtime --> analysis
    app_runtime --> artwork
    app_runtime --> cd_import
    app_runtime --> chromecast
    app_runtime --> device_mtp
    app_runtime --> device_sync
    app_runtime --> domain
    app_runtime --> i18n
    app_runtime --> ipod
    app_runtime --> library_store
    app_runtime --> metadata
    app_runtime --> metadata_remote
    app_runtime --> pioneer
    app_runtime --> playback
    app_runtime --> search
    app_runtime --> settings
    app_runtime --> smart_shuffle
    artwork
    cd_import
    cd_import --> domain
    chromecast
    chromecast --> domain
    chromecast --> playback
    desktop
    desktop --> app_runtime
    desktop --> profiler
    device_mtp
    device_mtp --> device_sync
    device_mtp --> domain
    device_sync
    device_sync --> domain
    device_sync --> ipod
    device_sync --> ipod_games
    device_sync --> pioneer
    domain
    genius
    hashab
    dsp
    i18n
    ipod
    ipod --> artwork
    ipod --> domain
    ipod --> hashab
    ipod_games
    library_store
    library_store --> artwork
    library_store --> domain
    metadata
    metadata --> artwork
    metadata --> domain
    metadata_remote
    metadata_remote --> artwork
    metadata_remote --> domain
    pioneer
    pioneer --> artwork
    pioneer --> domain
    playback
    playback --> domain
    profiler
    search
    search --> domain
    settings
    settings --> domain
    smart_shuffle
    smart_shuffle --> domain
    ui_gtk
    ui_gtk --> app_runtime
    ui_gtk --> artwork
    ui_gtk --> desktop
    ui_gtk --> domain
    ui_gtk --> genius
    ui_gtk --> i18n
    ui_gtk --> ipod
    ui_gtk --> ipod_games
    ui_gtk --> library_store
    ui_gtk --> metadata
    ui_gtk --> metadata_remote
    ui_gtk --> playback
    ui_gtk --> profiler
    ui_gtk --> settings
    xtask
```

## Autoridad, comunicación y trabajo en segundo plano

`ApplicationRuntime` conserva el estado que necesita la sesión: catálogo en memoria, cola, preferencias y servicios. `LibraryHydrationWorker` carga la biblioteca fuera del hilo GTK después del primer ciclo libre (*idle*) y `LibraryHydrationSnapshot` transporta el resultado. Así, la ventana puede aparecer antes de que toda la biblioteca esté disponible. Por eso «ya hay ventana» y «ya puedo recorrer todas las canciones» son mediciones distintas.

Las operaciones de biblioteca tienen tres fases: preparación, ejecución y aplicación del resultado. Por ejemplo, `prepare_library_scan` reúne el catálogo previo, la raíz, las exclusiones, los servicios y la cancelación; `run_library_scan_task` hace el trabajo; `apply_library_scan_result` adopta el catálogo y despierta las tareas derivadas. `LibraryChanges` comunica cambios sin reconstruir cada vista por cualquier edición.

Los planificadores de análisis, consultas en línea, dispositivos y Smart Shuffle usan trabajadores y canales. Cancelar es una petición cooperativa, no matar un hilo en una instrucción arbitraria. La escritura de etiquetas tiene un único trabajador: serializarla evita que dos operaciones de lectura, modificación y escritura se pisen entre sí. Su cola de salida persistente (*outbox*) guarda intenciones junto con la edición canónica de SQLite y después resuelve de nuevo la ruta y el valor actuales.

`SqliteLibraryStore` protege la conexión y delega el SQL en módulos por tabla. Un `Arc` comparte servicios entre tareas y un bloqueo de conexión delimita el acceso. Esto no significa que la aplicación tenga una transacción gigante ni que todo el trabajo se ejecute en paralelo.

Los hilos de flujo de audio de GStreamer tienen otra responsabilidad: mover audio. La transición sin pausas (*gapless*) usa estado sincronizado para la siguiente URI; la entrega de eventos al runtime permite actualizar la cola y la interfaz en el contexto apropiado. El detalle se desarrolla en [reproducción](05-reproduccion.md).

## Un ejemplo de extremo a extremo

Supón que cambias a cuatro estrellas la canción ficticia «Faro de papel», id 17. GTK solicita la acción; el runtime valida y persiste la valoración. SQLite conserva el cambio y, cuando corresponde escribir etiquetas, registra la intención persistente. Las vistas reciben el cambio y pueden recalcular una lista de canciones con cuatro estrellas. El trabajador intenta reflejar la valoración en el archivo. Si ese archivo desapareció, la valoración no se pierde: la biblioteca sigue siendo la autoridad y el reflejo queda pendiente.

Hacer que cada widget escribiera directamente sus propias etiquetas sería más corto al principio, pero haría mucho más difícil conservar esa secuencia al cancelar, reiniciar o cambiar una ruta. Usar las etiquetas como base principal tampoco resolvería listas, estadísticas ni archivos de solo lectura.

## Errores, límites y procedencia de las ampliaciones

Los servicios exponen errores tipados (`StoreError`, `MetadataError`, `PlaybackError`); el runtime los convierte en resultados de aplicación y avisos. `PlaybackBackendError` distingue además el fallo asíncrono descubierto después de aceptar *Play*. `NotificationCenter` concentra avisos persistentes y efímeros para que ninguna tarea invente otro canal de mensajes dentro de la barra de estado. Algunas conversiones reducen el detalle del error, así que conviene conservar el contexto del servicio al diagnosticar.

Rust no elimina por sí solo el código nativo. El espacio de trabajo declara `unsafe_code = "deny"` con excepciones localizadas para prioridad de procesos, inicialización regional y HashAB; no sería correcto describirlo como una prohibición absoluta sin excepciones. La envoltura segura sigue necesitando revisión.

La comparación de archivos con `d306c59` muestra ampliaciones concretas: `domain/src/{smart_json,song_options,equalizer}.rs`, `playback/src/{transitions,visualizer}.rs`, `app_runtime/src/{incoming,library_exchange,lastfm,podcasts}.rs` y `ipod/src/{nano,shuffle,photos}.rs`. El lector/escritor básico de iPod ya existía; atribuir todo ese crate a la evolución posterior borraría trabajo original.

Las pruebas usan implementaciones en memoria y `NullPlaybackService` para verificar coordinación sin hardware. Prueban contratos observables, no que cada plugin o firmware sea compatible. La compilación y el inventario de pruebas de esta edición se registran en [pruebas](17-pruebas.md). El grafo Cargo se contrastó con los 28 manifiestos; la separación de responsabilidades se verificó leyendo las implementaciones citadas, no deduciéndola del nombre de los crates.

## Referencias al código

- `Cargo.toml`: `workspace.members` y lints; `crates/*/Cargo.toml` y `xtask/Cargo.toml`: dependencias internas.
- `crates/app/src/main.rs`: construcción de servicios y resolución de almacenamiento.
- `crates/app_runtime/src/lib.rs`: `ApplicationRuntime`, comandos y servicios inyectados.
- `crates/app_runtime/src/library_hydration.rs`: `LibraryHydrationWorker`, `LibraryHydrationSnapshot`.
- `crates/app_runtime/src/library_scan.rs`: preparación, ejecución y aplicación del escaneo.
- `crates/app_runtime/src/{library_changes,metadata_writer,notifications}.rs`: cambios, outbox y avisos.
- `crates/library_store/src/{lib,sqlite}.rs`: `LibraryStore`, `SqliteLibraryStore` y acceso a la conexión.
- `crates/playback/src/lib.rs`: `PlaybackService`, `PlaybackEvent` y errores de backend.
