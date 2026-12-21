# Respaldar para poder volver

Una biblioteca musical acumula más que archivos. Las estrellas, el orden de las listas, las reproducciones, los marcadores y las partidas pueden representar años de uso. Volver a escanear una carpeta recupera títulos, pero no reconstruye necesariamente esa historia. El respaldo tiene que identificar qué datos son autoritativos y cuáles pueden generarse otra vez.

El proyecto protege esos estados con mecanismos diferentes: copias consistentes de SQLite, respaldos de juegos con SHA-256, manifiestos de sincronización y publicación atómica por archivo. Ninguno sustituye a todos los demás. Un manifiesto sabe qué se copió; un respaldo conserva bytes para recuperarlos.

## El mapa de lo que conviene conservar

| Estado | Qué protege | Recuperación y límites |
|---|---|---|
| Archivos originales | Audio, video, etiquetas, carátulas incrustadas | Copia independiente de los medios; no se reconstruyen desde la base |
| Biblioteca SQLite | Metadatos autoritativos, estrellas, listas, estadísticas, opciones, selección de dispositivos y cola persistente | Instantánea (*snapshot*) consistente y compatible con la versión de la aplicación |
| Configuración | Rutas, preferencias y selección de servicios | Copia revisada; no publicar credenciales ni rutas personales |
| Catálogos y eventos del iPod | Vista del firmware y actividad aún no importada | Respaldar juntos catálogo y eventos antes de reemplazarlos |
| Juegos y partidas | `Games_RO`, `GameData_RW`, `GameStats_WO`, autorización del mismo aparato | Respaldo verificado y restauración específica |
| Datos locales adicionales | Descargas de podcasts, biblioteca de juegos, archivos del usuario | No asumir que están debajo de la carpeta musical |
| Cachés | Conversiones, carátulas preparadas, análisis y formas de onda | Generalmente regenerables, pero pueden ahorrar mucho tiempo |

En Sustain la base gana frente a las etiquetas después de importar: rescatar solo el audio puede devolver valores antiguos de estrellas o metadatos si se reconstruye la biblioteca desde cero. Exportar XML o M3U ayuda a transportar datos, pero no equivale a una instantánea completa de SQLite y de sus opciones.

## SQLite y el diario WAL

Una base abierta puede tener cambios confirmados en `-wal` que todavía no están en el archivo principal. Copiar únicamente `biblioteca.sqlite` con un copiador de archivos no asegura una fotografía consistente. Por eso los caminos automáticos usan APIs de SQLite:

- Antes de migrar una base persistente, `backup_before_migration` utiliza `rusqlite::backup::Backup`, que incluye el estado confirmado visible en WAL.
- Antes de una edición múltiple, `SqliteLibraryStore::backup_before_batch_edit` usa `VACUUM main INTO ?1` y un nombre único con marca temporal en nanosegundos.
- El ayudante de respaldo periódico del empaquetado usa `sqlite3 .backup`, también una copia lógica consistente.

El respaldo previo a edición múltiple produce una copia nueva e independiente junto a la base. Si no hay almacenamiento persistente o falla la copia, devuelve error; no se puede afirmar que una base en memoria recibió el mismo respaldo. Una copia junto al original sirve para deshacer una operación, pero no protege si falla ese disco completo.

## Migrar sin reescribir la historia

El esquema actual del árbol documentado es **46**, definido por `CURRENT_SCHEMA_VERSION`. El registro es contiguo y no se modifican pasos publicados para «arreglar» instalaciones existentes: se agrega otro paso. Algunos documentos históricos aún hablan de 42; la autoridad para esta edición es `migrations.rs`.

`migrate` habilita claves foráneas, lee `PRAGMA user_version` y rechaza dos casos peligrosos: una base más nueva que la aplicación y una base sin versión que ya contiene tablas de la aplicación. Una base vacía se crea con esquema y contenido inicial en una sola transacción. Una base existente aplica cada migración pendiente en su propia transacción, actualizando la versión según el resultado.

Antes del primer cambio de una base existente se crea `<base>.antes-migracion-vN`, donde N es la versión destino. La copia se construye en un temporal exclusivo, se completa mediante la API de respaldo, se cierra y sincroniza; un enlace duro la publica sin reemplazar una copia anterior. Si ya existe un archivo regular con ese nombre se conserva la primera copia. Si la ruta es otro tipo de objeto o la operación falla, se aborta antes de migrar. Esta conservación no implica que una copia preexistente se vuelva a autenticar: conviene verificar y conservar su procedencia.

```mermaid
flowchart TD
    open[Abrir base] --> version[Leer user_version]
    version --> invalid[Rechazar versión futura o base ambigua]
    version --> current[Sin cambios si ya está actualizada]
    version --> snapshot[Snapshot consistente de base anterior]
    snapshot --> fail[Si falla: detener sin migrar]
    snapshot --> steps[Aplicar pasos pendientes en transacciones]
    steps --> ok[Conservar copia previa y versión final]
    steps --> rollback[Revertir el paso fallido]
```

El respaldo previo conserva el origen del conjunto de migraciones. Si falla un paso tardío, pueden haber terminado los anteriores; no se anuncia una reversión (*rollback*) de toda la serie como si fuera una única transacción. La copia anterior permite analizar y recuperar el estado de partida.

Entre los cambios recientes están la selección fija normalizada de listas inteligentes (42), imagen por episodio (43), contenido explícito (44), cola persistente de Last.fm (45) y notas de voz como tipo de medio (46). En particular, la migración de Last.fm marca el historial anterior como ya enviado para no reenviarlo masivamente al inaugurar la cola. Restaurar una base vieja no debe usarse para repetir scrobbles ya aceptados por un servicio externo.

## El respaldo periódico: implementación y sus límites

El árbol de desarrollo incluye un ayudante de empaquetado y una unidad y temporizador (*timer*) de systemd. El temporizador combina calendario diario, una ejecución después del arranque, persistencia y retraso aleatorio; el servicio usa prioridad baja. El ayudante acepta configuración por variables para directorio de datos, música y destino. Sus valores privados por omisión deben sustituirse por configuración al exportar; no son una receta pública universal.

La base se copia mediante `.backup` a un temporal local y después al destino con fecha; retiene las 30 copias de base más recientes. Una segunda ejecución del mismo día puede sustituir la copia diaria. La música se replica con `rsync -a --inplace` y **sin `--delete`**. Eso evita propagar la desaparición de una canción al respaldo, pero puede actualizar un archivo existente y no conserva versiones de cada edición. `--inplace` tampoco publica cada archivo remoto de forma atómica. Llamarlo «archivo inmutable» sería falso.

El ayudante comprueba que el directorio padre del destino sea un punto de montaje; si no está disponible, omite el trabajo. Registra errores y puede notificar. Su archivo de última ejecución se escribe incluso cuando alguna parte falla, por lo que esa marca por sí sola no acredita éxito. Hay que comprobar resultado, registro y contenido. No es un gestor integrado de respaldo completo de todos los iPods ni incluye automáticamente podcasts, configuración o juegos fuera de sus rutas seleccionadas.

## El iPod requiere una fotografía coherente

Antes de escribir un iPod se requieren respaldo vigente, estadísticas preservadas y vista previa de cambios. La etapa `BackingUp` del sincronizador no demuestra una copia completa: en el código corresponde a la importación previa de estadísticas. La regla operativa es más amplia que esa etapa de la interfaz.

Para Classic se conserva al menos iTunesDB y sus `Play Counts` originales juntos, además de medios y auxiliares necesarios para recuperar el aparato. En nano hay que preservar CDB, conjunto SQLite y eventos; en shuffle, SD y Stats, sin sustituirlos por un catálogo de otra familia. Los eventos por posición solo son interpretables con el catálogo de su generación.

El manifiesto local y `CatalogueRecord` registran archivos e identidades conocidas; no contienen las copias musicales. Ayudan a reanudar y a rechazar una biblioteca ajena, pero si se pierde el disco del iPod no pueden reconstruir sus archivos sin la biblioteca o el respaldo. Las marcas de estadísticas y sus informes también se conservan al investigar un fallo: borrarlas puede convertir un reintento en una importación duplicada.

Una restauración musical general no debe sobreescribir `IC-Info*`, `Games_RO`, `GameData_RW` ni `GameStats_WO`. Volver a una iTunesDB anterior y volver a unas partidas anteriores son decisiones distintas. La autorización está vinculada al aparato; no se extrapola su utilidad a otro iPod por tener el mismo modelo.

## Respaldos específicos de juegos

`ipod_games::operaciones::respaldar` registra cada ruta con tamaño y SHA-256 en `respaldo-juegos.json` y verifica las copias. `restaurar` valida primero todo el conjunto; después copia lo ausente, deja lo idéntico e informa diferencias. Reemplazarlas requiere una opción explícita. No borra archivos adicionales del destino.

Antes de desinstalar se respalda juego y partidas y se escribe un diario. La recuperación de una desinstalación interrumpida vuelve a verificar ese respaldo antes de devolver archivos o terminar la operación. Antes de abrir una herramienta externa de autorización, la ventana respalda todo iTunes y las carpetas de partidas. Esas copias pueden contener material sensible y nunca forman parte de una publicación del código.

El manifiesto y SHA-256 detectan que la copia cambió; no hacen confiable un respaldo de origen desconocido ni sustituyen controles de acceso. La validación se usa sobre respaldos locales. No se descargan ni distribuyen autorizaciones como supuestos «archivos de reparación».

## Recuperación sobre una copia: ejemplo ficticio

Supongamos una biblioteca de prueba en `/srv/ejemplo/biblioteca.sqlite` y un respaldo consistente en `/srv/rescate/biblioteca-copia.sqlite`. Los nombres son ficticios. Se cierra la aplicación que escribe y se conserva una copia del estado dañado para diagnosticarlo. Primero se inspecciona el respaldo sin modificarlo:

```sh
sqlite3 -readonly /srv/rescate/biblioteca-copia.sqlite 'PRAGMA integrity_check; PRAGMA user_version;'
sqlite3 -readonly /srv/rescate/biblioteca-copia.sqlite 'PRAGMA foreign_key_check;'
```

El primer resultado debe ser `ok` seguido de una versión que la aplicación sepa abrir; la comprobación de claves foráneas no debe devolver infracciones. Estas consultas no demuestran que los archivos musicales referenciados existan. Se compara también el inventario de pistas, listas, estrellas y últimas reproducciones con lo esperado.

Después se crea una **copia de trabajo nueva** del respaldo y se prueba con una instancia aislada, mediante `--database` y `--config`, o con `--local-scope` en un directorio de ensayo. No se abre el respaldo único como base de trabajo: el arranque podría migrarlo. Se revisa la raíz musical de esa configuración y se mantiene desactivada cualquier escritura al iPod. Solo tras verificar la copia se realiza la sustitución operativa con la aplicación cerrada y sin mezclar archivos WAL de otra base.

Para un iPod interrumpido durante una copia, el primer camino suele ser reconectar y reintentar con su diario y catálogo reconocidos, no restaurar a ciegas una carpeta completa. Si falla la comprobación de identidad, se inspecciona el catálogo actual y el respaldo; no se elimina la protección para forzar una escritura. La recuperación de FAT o del firmware es otra operación y no está implementada como «restaurar iPod» en estos motores.

## Cómo se comprobó

`migration_regression_tests.rs` construye bibliotecas sintéticas desde versiones anteriores hasta la versión actual, compara datos estables, integridad, claves foráneas y reapertura idempotente. Incluye un archivo de prueba (*fixture*) independiente del esquema 26 de Sustain original 0.10.2. Esa referencia evita que todas las pruebas reproduzcan el mismo posible error del registro actual.

`backup_and_failed_migration_preserve_data` mantiene datos confirmados en WAL, bloquea el destino de respaldo y comprueba que no cambian datos ni versión; después inyecta un paso SQL fallido y verifica la reversión, el contenido del respaldo y la conservación de la primera copia al reintentar. `batch_edit_backup_is_independent_and_includes_wal` comprueba instantáneas separadas y la lectura de los datos respaldados. Son pruebas sobre archivos sintéticos, no restauraciones de bases personales.

Las pruebas de juegos cubren respaldo dañado y recuperación interrumpida. Las simulaciones de desconexión de `device_sync` comprueban reanudación y protección de copias anteriores. La recuperación histórica de juegos en un Classic 7G, con comprobación de partidas el 28 de noviembre de 2026, es evidencia física de ese caso; no certifica una restauración integral de cualquier iPod ni la recuperación de un disco averiado.

No hay evidencia aquí de un simulacro periódico completo que destruya y reconstruya todo el entorno desde los respaldos públicos. La retención de bases, los avisos y las copias consistentes son mecanismos implementados; la posibilidad de recuperar depende además de medios disponibles, rutas correctas, derechos de acceso y verificación del resultado.

Referencias: `crates/library_store/src/migrations.rs` (`migrate`, `backup_before_migration`, `CURRENT_SCHEMA_VERSION`), `sqlite.rs` (`backup_before_batch_edit`), `migration_regression_tests.rs` y `lib_tests.rs`; `crates/app_runtime/src/{device_sync,ipod_plays}.rs`; `crates/device_sync/src/{engine,journal,ipod_library}.rs`; `crates/ipod_games/src/operaciones.rs` (`respaldar`, `restaurar`, `recuperar`); `crates/ui_gtk/src/games_dialog.rs` (`preparar_iopenpod`). El ayudante de empaquetado y los registros internos de migraciones, desconexiones y juegos se revisaron como evidencia del desarrollo, sin convertir sus rutas privadas en configuración pública.
