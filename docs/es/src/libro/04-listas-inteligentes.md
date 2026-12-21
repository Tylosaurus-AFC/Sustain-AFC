# Listas que se calculan

Una lista normal conserva miembros y posiciones. Una lista inteligente conserva una pregunta: «¿qué canciones cumplen estas condiciones ahora?». La diferencia parece pequeña hasta que una canción gana una estrella, pasa un día o se escucha en el iPod. Entonces la pregunta puede tener otra respuesta sin que arrastres una sola fila.

Sustain ya tenía reglas tipadas y un evaluador. Sustain300e añadió intercambio JSON, casillas, selección congelada, tipos de medio y traducción a reglas del iPod. El árbol de referencia de este capítulo es `ebbc307`. Hay una limitación central: **el modelo interno vigente es plano**. La existencia de reglas nativas del iPod no implica soporte de grupos anidados arbitrarios en el editor.

## De una pregunta a tipos concretos

`SmartPlaylist` contiene id, nombre, carpeta, posición y un `SmartPlaylistRuleSet`. Este último tiene criterio `All` o `Any`, un vector de reglas, límite opcional, filtro `checked_only` y miembros congelados opcionales. `All` exige cumplir todas las reglas; `Any`, al menos una. Un conjunto sin reglas no selecciona canciones, y el runtime rechaza guardarlo desde el flujo normal.

| Familia | Campos y operaciones |
|---|---|
| Texto | Título, artista, álbum, artista del álbum, compositor, género, nombre de archivo, tonalidad, comentario; contiene, no contiene, es, no es, empieza y termina |
| Número | Reproducciones, saltos, pista, disco, año, duración en segundos, kbps y BPM; `=`, `!=`, `>`, `>=`, `<`, `<=` |
| Valoración | Comparadores numéricos sobre estrellas validadas por `Rating` |
| Fecha | Agregada, última reproducción y último salto; antes/después de fecha, dentro/fuera de últimos días, presencia/ausencia |
| Otros | Casilla, letra, archivo presente/faltante y máscara de tipo de medio |

Texto, números y fechas también distinguen entre valor vacío y presente. Una duración desconocida no es lo mismo que duración cero. Una última reproducción ausente no debe convertirse silenciosamente en «escuchada ayer». La normalización de texto procede de las reglas de búsqueda y no depende de cómo se vean las mayúsculas en la tabla.

`SmartPlaylistMatcher` lee el reloj una sola vez por evaluación y prepara constantes por regla: texto normalizado, ventanas temporales y calendario. Así todas las canciones se comparan contra el mismo «ahora» y no se repite ese trabajo en cada fila.

## Límite, orden y actualización

Primero se evalúan las condiciones, incluido `checked_only`, y después se aplica el límite. `SmartPlaylistLimit` requiere una cantidad positiva y un método de selección. Hay orden por álbum, artista, género o título; valoración alta/baja; reproducción reciente/antigua; más/menos escuchadas; fecha de agregado reciente/antigua; y aleatorio. El modelo expresa un límite de **canciones**, no un presupuesto en minutos o gigabytes. La tabla puede tener su propio orden de presentación; no hay que confundirlo con el criterio que decide cuáles entran al cupo.

Las listas vivas se consultan sobre el catálogo actual. Los cambios de biblioteca y de estadísticas pueden alterar su resultado; el evaluador también calcula `selection_changes_at` para los vencimientos relativos por paso del tiempo. Una fecha de calendario usa el calendario suministrado por el reloj, mientras que una ventana de días usa intervalos de 86 400 segundos.

Para `live: false`, el analizador (*parser*) marca una selección que debe congelarse. Al crear o editar, `freeze_smart_playlist_selection` calcula los ids una vez y conserva su orden. `None` significa dinámica; `Some([])` significa fija vacía. Al consultar una lista fija se resuelven los ids conservados y se omiten los eliminados: no se vuelve a decidir su membresía por las reglas actuales. Renombrarla sin cambiar reglas conserva incluso una selección fija vacía.

## Ejemplo reproducible con datos ficticios

Queremos hasta dos canciones con cuatro estrellas o más, escuchadas en los últimos 30 días, eligiendo las menos reproducidas:

```json
{
  "nombre": "Volver a escuchar",
  "match": "all",
  "rules": [
    {"field": "Valoración", "op": "mayor o igual", "value": 4},
    {"field": "Última reproducción", "op": "menor que", "value": "30 días"}
  ],
  "limit": 2,
  "sort": "Menos reproducidas",
  "live": true
}
```

La representación siguiente es pseudocódigo fiel a los tipos; se omiten los constructores de `Rating` y `NonZeroU32`:

```text
SmartPlaylistRuleSet {
    checked_only: false,
    frozen_track_ids: None,
    match_kind: All,
    rules: [Rating(GreaterThanOrEqual, 4), DateInLast(LastPlayed, 30)],
    limit: Some(count = 2, selection = LeastOftenPlayed)
}
```

| Id | Canción | Estrellas | Última escucha, hace | Reproducciones | Cumple |
|---|---|---:|---|---:|---|
| 17 | Faro de papel | 4 | 2 días | 20 | Sí |
| 18 | Patio orbital | 5 | 10 días | 3 | Sí |
| 19 | Lluvia de cobre | 3 | 1 día | 1 | No |
| 20 | Mapa de espuma | 5 | 40 días | 2 | No |
| 21 | Tren de semillas | 4 | 5 días | 8 | Sí |

El resultado es **18, 21**. El id 17 cumple, pero queda fuera del límite. Si la 18 acumula más escuchas, la selección puede cambiar. Con `live: false` se conservarían los ids calculados al guardar.

En este dialecto JSON, «menor que 30 días» compara antigüedad y se convierte en `DateInLast`. «Menor que ayer» se transforma en `DateNotInLast(DateAdded, 1)` cuando el campo es fecha añadida; no es un sinónimo general de comparación entre fechas absolutas. Meses y años en duraciones son aproximaciones de 30 y 365 días. Para fechas explícitas se admite el formato ISO `AAAA-MM-DD`.

## Grupos anidados: lo que sí se aplana y lo que se rechaza

`SmartPlaylistRule` no tiene variante `Group`. `rules_from_json` recorre grupos JSON y aplana los equivalentes: `All(A, All(B, C))` se vuelve `All(A, B, C)`. Un grupo con una sola regla puede integrarse aunque su criterio difiera. En cambio, un grupo de varias reglas con criterio distinto al padre devuelve error.

```mermaid
flowchart TD
    A[all] --> B[valoración >= 4]
    A --> C[any]
    C --> D[género es Rock]
    C --> E[género es Jazz]
```

Esta pregunta, «cuatro estrellas y además Rock o Jazz», **no se puede importar como ese árbol** en la versión descrita. Aplanarla a `all` exigiría dos géneros simultáneos; a `any` aceptaría canciones sin cuatro estrellas. Rechazarla evita una conversión falsa. Construir un árbol recursivo en dominio, almacenamiento, editor y escritor sería una ampliación futura, no algo que se obtenga agregando una llave al JSON.

El importador admite un objeto o un arreglo de listas, valida reglas y órdenes, y produce errores en vez de adivinar campos desconocidos. La exportación conserva reglas y opciones, pero no exporta como contrato portátil los ids SQLite de una selección fija. Importar `live: false` en otra biblioteca calcula allí una nueva selección al guardarla. El diálogo GTK de JSON conecta ese intercambio con los comandos del runtime.

## XML de iTunes: intercambio de miembros

El XML plist usa ids, metadatos y listas de miembros. `library_exchange::itunes_xml` genera ids persistentes derivados del id SQLite; las estrellas se multiplican por 20. La ventana obtiene los ids resueltos también de las inteligentes y los entrega como `ExchangePlaylist`.

Eso permite intercambiar el resultado de una lista inteligente como lista fija, pero **no garantiza una ida y vuelta de su definición**. En este módulo no se serializan `Smart Info` y `Smart Criteria` como un árbol equivalente de iTunes. El lector de listas XML/M3U resuelve archivos y reporta faltantes. Los importadores históricos específicos de iTunes no deben confundirse con un editor universal de todos sus criterios.

## Del dominio al firmware: MHOD 50 y 51

El iPod puede evaluar ciertas listas sin depender de que el programa esté abierto. `device_sync::ipod_library::smart_rules` intenta traducir cada regla a campos y acciones del formato nativo. Si alguna no tiene equivalente, devuelve `None`: se envían los miembros ya calculados como una lista fija. Letras, faltantes y ciertos campos de texto no deben anunciarse como criterios nativos universales.

La traducción escala la duración a milisegundos y las estrellas a 0–100. Como el comparador entero nativo no ofrece directamente todos los operadores del dominio, `Rating >= 4` se expresa como `rating > 79`: campo `0x19`, acción `0x10`. No sería equivalente usar `> 4`. Para fechas absolutas se usa el desplazamiento de época Mac de 2 082 844 800 segundos; las relativas llevan el identificador `0x2dae2dae2dae2dae`, días negativos y unidades de 86 400 segundos.

El escritor de `itunesdb.rs` produce:

- **MHOD 50**, preferencias: actualización viva, verificación de reglas, límite, método de orden, casillas y sentido inverso. El registro tiene 0x60 bytes; `checked_only` está en +0x24 y el orden inverso en +0x25.
- **MHOD 51**, criterios: encabezado `SLst`, número de reglas y coincidencia `all`/`any`; el cuerpo usa big-endian. Los textos se codifican en UTF-16 big-endian y los valores numéricos llevan su carga estructurada.

El encabezado exterior MHOD sigue sus propias convenciones de orden de bytes (*endianness*); no se puede escribir todo el registro como una estructura nativa de Rust. `SmartRules` y `SmartValue` separan los valores lógicos de su serialización.

### Por qué no escribir con libgpod

En la investigación histórica se comprobó que reescribir mediante libgpod recortaba listas de iTunes con reglas anidadas. Se adoptó la regla de no usarlo para escribir la base. Sirve como referencia para registros planos, no como garantía de conservación de todas las extensiones de Apple. La muestra `libgpod_spl.hex` permite comparar bytes del escritor propio.

Hay dos límites independientes: evitar el recorte de libgpod y representar una pregunta anidada en nuestro modelo. El escritor propio resuelve el primer riesgo en los registros que construye; el modelo plano sigue sin resolver el segundo. Tampoco se promete conservar cualquier registro desconocido al reconstruir una base ajena.

## Qué se ha demostrado

Las pruebas de `smart_json.rs` cubren lectura, exportación y rechazo de grupos incompatibles. Las del evaluador usan relojes controlados para límites, fechas, vacíos y selección. SQLite tiene regresiones para listas fijas y migraciones de sus miembros. `device_sync/src/tests/ipod.rs` verifica traducción de comparadores, fechas, casillas y tipo de medio; `ipod/src/itunesdb/tests.rs` inspecciona los registros serializados.

Comparar bytes demuestra estructura y semántica codificada en los casos cubiertos. No demuestra que todo firmware muestre, ordene o actualice la lista igual que el evaluador del escritorio. Las validaciones históricas de bases escritas y las comprobaciones físicas pendientes son categorías distintas. No se realizó una nueva escritura en un iPod para redactar este capítulo.

## Referencias al código

- `crates/domain/src/{smart_playlist,smart_playlist_evaluation,smart_playlist_evaluation_tests,smart_json}.rs`: modelo, reloj, selección y dialecto JSON.
- `crates/app_runtime/src/smart_playlists.rs`: `freeze_smart_playlist_selection`, creación y edición.
- `crates/library_store/src/sqlite/smart_playlists.rs`: persistencia de reglas y miembros.
- `crates/ui_gtk/src/{smart_json_dialog,smart_playlist_editor,library_exchange}.rs`: editor e intercambio.
- `crates/app_runtime/src/library_exchange.rs`: `itunes_xml`, `import_playlists`.
- `crates/device_sync/src/ipod_library.rs`: `smart_rules` y respaldo a lista fija.
- `crates/ipod/src/{model,itunesdb}.rs`: `SmartRules`, `SmartValue`, `smart_preferences`, `smart_rules`.
