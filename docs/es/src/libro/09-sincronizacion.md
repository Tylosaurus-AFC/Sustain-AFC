# Sincronizar es una operación de ida y vuelta

El problema inicial no era llenar el iPod: era hacerlo sin perder lo escuchado fuera de casa. El firmware anota reproducciones, saltos y estrellas en archivos asociados a su catálogo actual. Si el programa sustituye primero ese catálogo y luego intenta leerlos, puede atribuir una reproducción a otra canción o perderla por completo. La sincronización empieza por recuperar información antes de preparar el siguiente viaje.

Sustain-AFC tiene un coordinador en `app_runtime`, un motor incremental en `device_sync` y escritores de formatos en `ipod`. La interfaz pide un plan y recibe progreso; las operaciones de disco se ejecutan fuera del hilo GTK. No hay un único «copiar al iPod» que trate igual al Classic, al nano y al shuffle.

```mermaid
flowchart TD
    detect[Detectar volumen e identidad] --> read[Leer estadísticas con el catálogo anterior]
    read --> ledger[Aplicar diferencias y guardar marcas]
    ledger --> select[Resolver selección y opciones]
    select --> prep[Preparar conversiones, huellas y carátulas]
    prep --> plan[Comparar manifiesto y archivos presentes]
    plan --> audio[Publicar copias musicales]
    audio --> formats[Publicar índices según el modelo]
    formats --> stale[Retirar sobrantes propios si se autorizó]
    stale --> finish[Guardar estado y ajustar reloj]
    finish --> eject[Expulsión segura y prueba en el aparato]
```

El diagrama representa la ejecución; la vista previa de la interfaz puede calcularse antes de la lectura final de estadísticas. Una confirmación antigua no vuelve inmutables el volumen ni los archivos: el trabajador vuelve a consultar datos y verifica condiciones al ejecutar.

## Detección y límites antes de escribir

`ipod_library::identify` consulta datos del volumen y `iPod_Control/Device/SysInfo`; si no basta, usa ids USB para nano 6G/7G y shuffle 3G/4G. Rechaza volúmenes HFS+, volúmenes de solo lectura, modelos desconocidos y aparatos cuyo esquema de firma exige un GUID que no se pudo obtener. El GUID puede venir de SysInfo o del prefijo hexadecimal de la serie USB; ese dato no debe acabar en ejemplos públicos.

`ensure_library_is_ours` permite una iTunesDB conocida por tamaño y SHA-256, una sin pistas o una ausente. En nano se comprueba CDB cuando existe. Para una base ajena presente se devuelve un bloqueo. Hay una limitación concreta en shuffle: esta función sigue consultando la ruta iTunesDB y no autentica directamente iTunesSD; si DB falta, permite continuar. Por tanto, no debe extrapolarse su barrera de adopción a una SD ajena. Las comprobaciones de estadísticas, los nombres propios y el manifiesto aportan otras defensas, sin convertirlas en una prueba de propiedad de todo el volumen.

El árbol de desarrollo conserva además un interruptor explícito de escritura y una comprobación de `Play Counts` leído. Son salvaguardas heredadas de los primeros ensayos; no reemplazan el respaldo ni la vista previa. La detección de modelo tampoco es una prueba física de compatibilidad.

## Volver con reproducciones: tres lectores

### Classic: posiciones, ids y una marca del contenido

`ipod_plays::read_with_manifest` lee `Play Counts` antes de la escritura. `ipod::read_play_counts` exige cabecera `mhdp`, longitud de entrada válida y el mismo número de entradas que pistas en la base anterior. La entrada N se empareja con el `dbid` de la pista N; usar el catálogo nuevo sería incorrecto aunque ambos tuvieran el mismo número de filas.

La marca de lectura guarda el SHA-256 del archivo leído. Si su contenido es idéntico, una segunda lectura no aplica cambios. Otra marca, ligada al resumen (*digest*) del catálogo, conserva los contadores ya aplicados por `dbid`. `apply_entries_at` calcula:

```text
reproducciones_nuevas = contador_actual.saturating_sub(contador_ya_aplicado)
saltos_nuevos         = saltos_actuales.saturating_sub(saltos_ya_aplicados)
```

Así, si una sincronización se interrumpe y vuelves a escuchar música, la siguiente lectura aplica solo el incremento y no todo el acumulado. Las estrellas se actualizan como estado actual; no se suman. Las fechas locales Mac se convierten a UTC según la zona del sistema. Se añaden eventos locales de reproducción para estadísticas y la cola integrada de Last.fm.

### nano: Dynamic.itdb es la fuente de estadísticas

`read_nano` abre `Dynamic.itdb` y `Library.itdb` en modo de solo lectura. Para cada pista calcula primero `max(play_count_user - play_count_user_original, 0)` y lo mismo para saltos. Después descuenta lo registrado en el diario de importación. La generación está ligada al contenido de `Library.itdb` y, si existe, CDB. Las estrellas de `item_stats` se validan entre 0 y 100 en pasos de 20 y se comparan con el estado común/anterior.

El id directo solo se acepta si pertenece al manifiesto de esta biblioteca. Si el id desapareció tras una fusión, se admite una coincidencia única por artista y título normalizados y duración a no más de 2,000 ms. No se elige el primero entre varios candidatos. Los casos sin pareja preservan información de diagnóstico en vez de adjudicarla a una canción parecida. El `Play Counts` auxiliar del nano se marca como leído después de esta importación; no se suma de nuevo.

### shuffle: el orden pertenece a iTunesSD

`read_shuffle` interpreta `iTunesStats` según la variante de `iTunesSD`; las posiciones de este último determinan las rutas. Usa el manifiesto para emparejarlas y, cuando hay un catálogo auxiliar, puede recurrir a una coincidencia única de metadatos y duración con el mismo margen de 2 segundos. No presupone que el catálogo auxiliar tenga el mismo orden.

La generación se deriva de SD y de la base auxiliar disponible, porque SD puede quedar idéntico después de sincronizar. Un registro por posición guarda lo ya aplicado. Si el aparato no aporta una fecha válida, toda la lectura usa una misma hora estimada; un CSV conserva expresamente esa condición fuera de `play_events`, cuyo esquema no tiene esa bandera. También se preservan pistas sin pareja en un informe. La hora de importación no debe presentarse como la hora exacta de escucha.

Tras sincronizar, el firmware puede no recrear `iTunesStats` hasta usar el aparato. Su ausencia se admite cuando existe el registro propio de una lectura anterior; sin ese antecedente se bloquea la lectura. Ese caso es distinto de un archivo presente y mal formado.

Los diarios y diferencias están cubiertos por pruebas de reintento. No constituyen una transacción distribuida exactamente una vez: las actualizaciones de SQLite y las marcas del dispositivo se escriben en pasos separados. Un corte justo entre ambos necesita diagnóstico; no debe anunciarse inmunidad absoluta ante cualquier pérdida de energía.

## Selección, vista previa y preparación

El coordinador resuelve biblioteca completa, listas, artistas, selección manual y casillas marcadas; suma medios según las opciones por dispositivo. El modo manual conserva una selección explícita, alimentada por arrastre o autollenado. Elegir una lista inteligente fija sus miembros para esa ejecución; cuando las reglas tienen equivalencia se serializan también para el firmware. Las reglas sin equivalencia se materializan como lista normal.

`engine::plan` calcula altas, sustituciones, archivos sin cambios, bajas propuestas, formatos no reproducibles y espacio. `compute_diff` compara rutas como las compara el dispositivo, además de manifiesto, huella y tamaño presente. Las rutas musicales son estables: `F{id mod 50}/S{id en base 36, mínimo seis dígitos}.{ext}`. La canción ficticia id 51 termina en `F01/S00001f.mp3`; editar su título no crea otra ruta.

El espacio necesario para sustituir una copia incluye el archivo temporal completo: la copia anterior sigue ocupando su lugar hasta el renombrado. `ipod_copy_peak` calcula ese máximo durante la secuencia y no adelanta el espacio de bajas que todavía deben conservarse. Esta decisión corrigió falsos bloqueos al reemplazar AAC en dispositivos pequeños sin sacrificar la copia anterior si falla la transferencia.

`prepare_sync_request` reutiliza cachés por receta, opciones y estado del original; en pistas ya presentes compara tamaño, fecha y opciones del manifiesto para evitar abrir y recomprimir todo cada vez. Una caché de conversión es regenerable; el original no. La lectura de carátula se puede repetir sin convertir de nuevo el audio. La fuente se comprueba antes de copiar para detectar cambios mientras se preparaba.

El Classic conserva las copias nativas cuando no se pide recompresión; el motor modular de audio actúa en shuffle o cuando hay compresión elegida. Los formatos incompatibles y las fuentes sin pérdida siguen sus rutas de conversión específicas. El shuffle recibe audio, incluso cuando la fuente es video; no se le envía un catálogo de video. Los detalles de niveles y recetas están en [Volumen](10-volumen.md).

## Orden de publicación por motor

| Fase | Classic | nano 6G/7G | shuffle 3G/4G |
|---|---|---|---|
| Copias | Audio preparado | Audio preparado | Audio preparado |
| Auxiliares | `.ithmb`, ArtworkDB; Extras Genius cuando corresponde | `.ithmb`, ArtworkDB; SQLite y CBK | WAV VoiceOver |
| Eventos antiguos | Retirar `Play Counts` y `OTGPlaylistInfo` ya preservados | Retirar eventos auxiliares ya leídos | Retirar `iTunesStats` y `iTunesPState` ya preservados |
| Catálogo | iTunesDB firmada | iTunesCDB firmada y después iTunesDB vacía | iTunesSD |
| Posterior | Carátulas obsoletas propias; fotos si se eligieron | Carátulas obsoletas propias | Estado final del catálogo |

La tabla simplifica el orden: en Classic la retirada de eventos precede a Extras; en nano precede a la publicación de SQLite. `write_catalogue` construye referencias solo para copias presentes, de modo que una fuente desaparecida que el motor pueda omitir no deja una pista nueva apuntando al vacío. Los errores de transporte no recuperables detienen la operación. Genius se poda a pistas efectivamente presentes antes de publicarse.

Cada copia correcta se registra enseguida mediante `ManifestJournal`. Antes de cambiar el catálogo se registran las identidades anterior y nueva; después se conserva solo la publicada. Así, si un corte ocurre entre el renombrado y el registro final, el siguiente intento reconoce cualquiera de las dos bases como propia. Las bajas de música son solo las del manifiesto y solo cuando `remove_stale` está autorizado. Esa capacidad de espejo no es permiso general para eliminar música: la política de uso exige respaldo y revisión para las operaciones destructivas.

## Qué significa «atómico» ante una desconexión

`DeviceRoot::publish_file_with` crea un temporal exclusivo en el mismo directorio, escribe y valida longitud, hace `flush` y `sync_all`, publica con `renameat` y sincroniza el directorio padre. Accede por descriptores relativos y rechaza enlaces y destinos no regulares. Un fallo anterior al renombrado deja la versión final anterior; un fallo posterior puede haber publicado la nueva aunque la llamada termine en error.

Esta garantía es **por archivo**, bajo las garantías del sistema de archivos y del hardware. No convierte todas las SQLite, CDB, audio y carátulas en una única transacción; un corte entre archivos puede dejar versiones mezcladas. Tampoco puede reparar por sí sola una FAT dañada o un dispositivo que no haya conservado escrituras. El orden de publicación reduce referencias rotas y el diario permite reanudar; el respaldo sigue siendo necesario.

Al reintentar, `cleanup_stale_temporary_files` limpia solamente nombres propios `.sustain-write-<pid>-<id>.tmp` en directorios conocidos de audio, bases, carátulas, voces y fotos. No recorre ni vacía indiscriminadamente todo el volumen. Los archivos ajenos y temporales de otros programas quedan fuera.

## Respaldar y proteger zonas ajenas

La etapa visual `BackingUp` de `DeviceSyncPreparation::run` acompaña la lectura de estadísticas. **No crea un respaldo completo del iPod.** El código leído no demuestra un respaldo total automático antes de cada sincronización. Las reglas operativas requieren una copia vigente, vista previa y ensayo sobre copia antes de operaciones de escritura importantes; el [capítulo de respaldos](15-respaldos.md) explica la diferencia.

La sincronización musical no administra `Games_RO`, `GameData_RW`, `GameStats_WO` ni `IC-Info.sidb`. Una restauración general de la carpeta iTunes debe excluir la familia `IC-Info*`; recuperar autorizaciones es una operación específica, no parte del catálogo musical. Tampoco debe sustituirse toda la carpeta `iPod_Control` para «arreglar» una base: contiene datos que el motor musical no posee.

Contactos, calendarios y notas se administran mediante otra superficie y otro manifiesto, fuera de `iPod_Control`. Las fotos del runtime están integradas para Classic mediante `family.is_classic()`: la existencia de serialización fotográfica no prueba un flujo equivalente en nano. El firmware y la restauración del sistema del aparato quedan fuera de estos motores.

## Un reintento ficticio

Una biblioteca suma 10 reproducciones de «Bruma de cartón». El Classic informa 3 nuevas; la lectura lleva el total a 13 y anota 3 aplicadas. La copia de otra canción falla antes de renombrarse y se conserva su archivo anterior. Después escuchas «Bruma» dos veces más: el mismo `Play Counts` informa 5. El reintento suma `5−3=2`, llega a 15, copia solo lo pendiente y publica el catálogo. El ejemplo presupone que las marcas anteriores se guardaron correctamente; no oculta la ventana de fallo entre base y diario.

## Evidencia y lo que todavía exige aparato

`ipod_disconnections.rs` inyecta `BrokenPipe` y temporales parciales al copiar audio y publicar catálogos en Classic, nano 6G y shuffle 4G, y al escribir carátulas y Genius en sus motores correspondientes. También verifica recuperación de espacio durante sustituciones y limpieza de temporales. Son simulaciones de transporte en carpetas temporales; no son una desconexión USB física.

`ipod_plays.rs` incluye relectura incremental de Classic, diferencias del nano y lectura de variantes shuffle con emparejamientos ambiguos y fechas estimadas. La regresión `la_musica_no_toca_juegos_partidas_ni_autorizacion` compara las zonas protegidas antes y después de sincronizar y retirar música propia. Los registros operativos del 2 de diciembre de 2026 documentan importación real de reproducciones y saltos en los tres aparatos de referencia; las listas Genius del 3 de diciembre añaden validación física específica. No amplían esas pruebas a cualquier generación ni a desconexiones reales. Esta edición documental no realizó nuevas escrituras en dispositivos.

Referencias: `crates/app_runtime/src/device_sync.rs` (`DeviceSyncPreparation::run`, `prepare_sync_request`, `build_worker_sync_request`), `ipod_plays.rs` (`read_with_manifest`, `read_nano`, `read_shuffle`, `apply_entries_at`); `crates/device_sync/src/{engine,ipod_library,device_root,journal}.rs` (`plan`, `compute_diff`, `ipod_copy_peak`, `write_catalogue`, `publish_file_with`, `ManifestJournal`); `crates/device_sync/src/tests/{ipod,ipod_disconnections}.rs`. La investigación de desconexiones y los registros de sincronización son evidencia histórica con los límites indicados.
