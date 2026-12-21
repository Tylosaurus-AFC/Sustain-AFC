# Qué pasa cuando presionas Play

La canción seleccionada no empieza a sonar porque GTK abra un MP3. *Play* inicia una conversación entre una cola, una biblioteca, un controlador de sesión y un motor de audio. Si esa conversación confunde «petición aceptada» con «ya está sonando», la posición se congela, las letras se atrasan y los contadores pueden sumar algo que nunca se oyó.

Sustain aportó el contrato de reproducción, la cola y el backend GStreamer. En Sustain300e se añadieron opciones por canción, ecualizador, transiciones, Sound Check y visualizador, entre otras ampliaciones. Aquí se sigue la implementación del árbol `ebbc307`, sin asumir que una prueba con salida simulada equivale a escuchar por altavoces.

## La ruta de una orden

1. La interfaz emite un `PlaybackCommand`, por ejemplo `PlayTrack { track_id, queue }`.
2. El runtime construye la cola solicitada, localiza la pista y comprueba el acceso a la fuente. Un archivo faltante recibe un tratamiento distinto al de un fallo de decodificación.
3. Se preparan opciones: rango, posición recordada, velocidad, curva de ecualización y ganancia.
4. `PlaybackService::play_track` recibe un `PlaybackSource`. El backend carga su URI y prepara GStreamer.
5. El estado puede pasar por `Loading`. El bus informa el comienzo efectivo mediante `Started`, o entrega un `FatalError` descubierto después de aceptar la petición.
6. El runtime administra la sesión, las estadísticas y la siguiente transición. La interfaz y MPRIS consultan ese estado, no un cronómetro inventado por el botón.

`PlayableId` distingue pistas de biblioteca, pistas de CD, podcasts y fuentes de YouTube Music. El ejemplo local no debe extenderse a todas las salidas remotas: cada backend tiene capacidades diferentes. `NullPlaybackService` conserva estados para pruebas, pero no decodifica ni reproduce.

## El pipeline real

`GStreamerPlaybackService::new` crea **`playbin`**, no una cadena escrita a mano para cada códec. GStreamer resuelve fuente y decodificadores. El programa instala un bin en la propiedad `audio-filter` con este recorrido:

```mermaid
flowchart TD
    PB[playbin: fuente y decodificador] --> C[audioconvert]
    C --> F[capsfilter: F32LE]
    F --> P[volume: preamplificación EQ]
    P --> E[equalizer-nbands: 10 bandas]
    E --> G[volume: ganancia de canción]
    G --> L[audiodynamic: limitador]
    L --> O[audioconvert]
    O --> T[scaletempo]
    T --> V[tee]
    V --> I[identity: salida del filtro]
    I --> S[Salida de audio de playbin]
    V -. visualizador activo .-> Q[queue acotada]
    Q --> FFT[spectrum]
    FFT --> K[fakesink sincronizado]
```

El audio pasa a flotante de 32 bits antes de aplicar ganancias. `audiodynamic` se configura como compresor hard-knee, umbral 1 y razón 0; limita muestras antes de la conversión de salida. Esto no garantiza por sí solo un control de pico verdadero tras un convertidor o códec externo.

El backend intenta usar `pulsesink` con propiedades de identificación de la aplicación. El servicio de sonido del escritorio y la salida elegida quedan fuera de ese filtro. Las pruebas pueden sustituir el sink por `fakesink` para evitar abrir un dispositivo de audio.

El bus de GStreamer entrega fin de flujo, errores, cambios relevantes y peticiones de pausa de la salida. La guardia (*guard*) de su observador (*watch*) debe vivir tanto como el servicio. Liberarla al terminar el constructor dejaría al reproductor sin enterarse de que acabó la canción: un silencio bastante bien tipado.

## La cola conserva el volante

`PlaybackQueue` representa fuente, cursor, elementos y opciones de aleatorio/repetición. El runtime atiende encolar después de la actual, agregar al final, quitar, reordenar, anterior y siguiente. El modo iTunes DJ tiene su propia lógica de próximas y recientes. Smart Shuffle usa su índice y contexto; no es lo mismo que mezclar una vez todos los ids.

Las canciones desmarcadas se omiten en el avance automático aplicable, y `skip_shuffle` interviene cuando hay aleatorio. Una petición explícita y un avance automático no tienen necesariamente la misma política. Preparar la transición no mueve todavía el cursor. Cuando llega `TransitionStarted`, se adopta la pista que ya empezó a sonar en lugar de cargarla de nuevo.

Las estadísticas se administran con `PlaybackSession` y registros pendientes del runtime. Presionar *Play* no suma incondicionalmente una reproducción. Pausas, saltos, fin y cambios de fuente se procesan como eventos de sesión. Los contadores se guardan en SQLite, no reescribiendo etiquetas en cada escucha.

## Gapless y crossfade son dos mecanismos

`prepare_next_transition` comprueba estado, opciones de ambas canciones, siguiente candidata, repetición y exclusiones. Los audiolibros quedan fuera de estas transiciones. Si ambas pistas están marcadas como parte de un álbum sin pausas y coinciden álbum y artista de álbum —o artista de respaldo—, se da prioridad a gapless. Si no aplica y el fundido está habilitado, se prepara crossfade con la duración configurada, de 1 a 12 segundos.

Para gapless, el backend usa la señal `about-to-finish` de `playbin` y prepara la URI siguiente. El hilo de flujo de audio intercambia el plan mediante estado sincronizado; la notificación permite actualizar el modelo. Es continuidad gestionada por el backend, no abrir otro archivo desde un callback de GTK después del silencio.

Para crossfade, `SeamlessPlaybackService` crea perezosamente otro `GStreamerPlaybackService` al acercarse al final. Hay dos pipelines durante el cruce. Un temporizador GLib de 25 ms controla las ganancias. Para un progreso normalizado `x`, las amplitudes siguen coseno y seno de `x·π/2`: salida `cos(x·π/2)`, entrada `sin(x·π/2)`, escaladas por el volumen general. Es una curva de igual potencia; señales correlacionadas todavía pueden sumarse de otra manera al oído.

El fundido no se anuncia hasta que la entrante está reproduciendo. El EOS o error del pipeline saliente no debe avanzar la cola por segunda vez. Al cancelar se retiran temporizador y reproducción saliente, y se restaura el volumen del activo. Pausa, salto y cambio de repetición también obligan a conservar coherencia entre la cola y el plan.

## Ecualizador y Sound Check

El ecualizador tiene diez centros: **32, 64, 125, 250, 500, 1 000, 2 000, 4 000, 8 000 y 16 000 Hz**. Curva y preamplificador se almacenan en décimas de dB, limitadas a −120…120, es decir, ±12 dB. Hay presets incorporados y propios. La selección por canción tiene prioridad sobre la curva global; apagar el ecualizador neutraliza ambas.

La construcción de `equalizer-nbands` se serializa porque el plugin registra tipos de banda y la construcción concurrente podía competir. Una prueba crea ocho servicios concurrentes y verifica las diez frecuencias. Un *mutex* pequeño alrededor de esa construcción es más específico que bloquear todo el motor de audio.

Sound Check consulta la sonoridad analizada con las versiones de analizador vigentes. La fórmula aplicada en el escritorio es:

```text
dB = clamp(-16 - LUFS_integrados, -20, +20)
ganancia = (1 + volumen_manual_porcentual / 100) × 10^(dB / 20)
```

Si la opción está apagada o no hay medición utilizable, la contribución de Sound Check es 0 dB. El volumen general del reproductor es otro factor; la preamplificación del ecualizador también es independiente. No se escribe esa ganancia dentro del original al pulsar *Play*.

Ejemplo ficticio: «Patio orbital» mide −20 LUFS y tiene ajuste manual −50 %. Se solicitan +4 dB: `0.5 × 10^(4/20)`, aproximadamente **0.7924**, antes del volumen general. El ejemplo comprueba la fórmula, no una percepción subjetiva de volumen. Las recetas de copias del iPod, especialmente del shuffle, tienen otra aplicación y se explican en el capítulo de [volumen](10-volumen.md).

## Opciones por canción

`SongOptions` conserva inicio/fin en milisegundos, marcador, recordar posición, omitir en aleatorio, álbum gapless, volumen y tipo de medio. `valid` valida el rango contra la duración conocida. La posición inicial puede venir del marcador; al terminar se restablece conforme al flujo de persistencia. Los audiolibros recuerdan posición y admiten velocidades 0.75, 1, 1.25, 1.5 y 2 mediante `scaletempo`, conservando el tono en los casos cubiertos por prueba.

El salto (*seek*) al inicio del rango se aplica después del *preroll*. Hacerlo demasiado pronto puede fallar porque todavía no se conoce el flujo. Los metadatos de la tabla, los límites de reproducción y la duración física del archivo son valores relacionados, pero no intercambiables.

## Visualizador y costo de mantenerlo abierto

`Analyzer` agrega una rama desmontable después de `scaletempo`: cola con descarte hacia adelante (*leaky downstream*) y máximo dos búferes, `spectrum` de **32 bandas cada 40 ms**, umbral −80 dB, sin fase, y `fakesink sync=true async=false`. La sincronización importa: una rama que consumiera audio adelantado podría desordenar las consultas de posición y el fundido.

Se conserva el último `SpectrumFrame`, no un historial ilimitado de mensajes. Cerrar el visualizador deshabilita el análisis, desenlaza la rama, libera el pad solicitado y limpia el cuadro. La ventana dibuja la representación con una paleta derivada de la carátula. No es un análisis de calidad del máster ni una razón para mantener FFT y temporizador activos con la ventana cerrada.

## Formatos, errores y recursos

La lectura de etiquetas y la reproducción tienen conjuntos de capacidades distintos. La compatibilidad de MP3, AAC/ALAC, FLAC, Ogg, WAV o AIFF depende también de los plugins instalados. Reconocer la extensión no garantiza decodificar un archivo dañado; un archivo con DRM no se vuelve reproducible por importarlo. El CD usa una fuente `cdda` con unidad y número de pista; las fuentes de red suman sus propios errores.

Los errores inmediatos incluyen backend ausente, ruta faltante y URI inválida. Los asíncronos incluyen fallos descubiertos durante *preroll* o reproducción. El backend comunica `FatalError` con identificación de la pista cuando está disponible. Una petición de pausa de la salida se lleva por el flujo de pausa del runtime. La suspensión conserva intención y posición y libera el dispositivo en un trabajador para no esperar en GTK.

Fuera del fundido hay un transporte activo; durante el cruce se duplican temporalmente decodificación y salida. El visualizador añade procesamiento. Las mediciones de [rendimiento](16-rendimiento.md) deben interpretarse con esas condiciones, además de los análisis en segundo plano.

## Pruebas y límites de la evidencia

Hay pruebas con tonos sintéticos y `fakesink` para rango, cambio de ganancia sin detener audio, limitación de muestras y velocidad con conservación de tono. Las de transiciones verifican avance y cancelación con audio generado. Las de runtime usan backends instrumentados para comprobar opciones y cola. Son evidencia automatizada de comportamiento; no son una sesión de escucha ni una medida de distorsión analógica.

La prueba histórica prolongada consultó `Playing` por intervalos y registró recursos. Eso prueba continuidad observada de estado, no ausencia de cada corte entre muestras. Crossfade, Sound Check y visualizador conservan pendientes de evaluación perceptiva o física en el registro de revisión del proyecto. Este capítulo no declara cerrados esos pendientes.

## Referencias al código

- `crates/domain/src/{playback,playback_session,song_options,equalizer}.rs` y `crates/domain/src/playback/`: cola, sesiones y opciones.
- `crates/app_runtime/src/playback.rs`: `handle_playback_command`, `prepare_next_transition` y eventos.
- `crates/app_runtime/src/{song_options,equalizer,ipod_transcode}.rs`: `song_gain`, precedencia y `sound_check_gain_db`.
- `crates/playback/src/lib.rs`: `GStreamerPlaybackService`, construcción del filtro, bus y pruebas sintéticas.
- `crates/playback/src/transitions.rs`: `SeamlessPlaybackService`, avance y cancelación.
- `crates/playback/src/visualizer.rs`: `Analyzer`, `SpectrumFrame`, rama desmontable.
- `crates/ui_gtk/src/{visualizer,sleep_monitor}.rs`: dibujo y suspensión.
