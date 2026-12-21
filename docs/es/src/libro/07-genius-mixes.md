# Genius Mixes: una identidad, muchas tandas

En la distribución pública, las mezclas consumen el mismo `genius-datos.json` preparado por `tools/genius/`. Ejecuta `bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline` para regenerarlo con SQLite y caché local; sin `--offline` puedes enriquecerlo con Last.fm y tu propia clave. El [capítulo 6](06-genius.md) y el [manual](../manual/genius.md) detallan rutas XDG, credenciales y pruebas. El ayudante también prepara `genius-sustain/`, conservando `activo` y `mixes-activo` si ya existen, pero no los crea ni escribe un iPod. Las herramientas históricas de evaluación mencionadas más abajo no forman parte del paquete público.

Una lista desde una canción tiene un punto de partida claro. Una mezcla debe conservar una identidad más amplia: una escena, una época o un rincón olvidado de la biblioteca. Elegir veinte canciones con el mismo género no resuelve cuánto pueden repetirse los artistas, cómo escoger doce mezclas distintas ni qué pasará cuando el iPod continúe por su cuenta.

Sustain-AFC conserva tres objetos diferentes: **definición** —quién pertenece—, **semillas** —desde dónde empezar— y **secuencia** —qué tocar aquí—. El grafo Genius del [capítulo 6](06-genius.md) aporta relaciones; la mezcla aporta intención. La selección para el dispositivo añade una cuarta decisión: cuáles caben y siguen teniendo sentido con la música que realmente lleva.

El estado descrito corresponde a `master` hasta `ebbc307`, revisado el 8 de diciembre de 2026. La denominación histórica «mezclas v2.1» no congela el motor: `Motor::candidatas` aplica la configuración cargada, generada por omisión como v2 final mejorado.

## Lo que mostró una base de iTunes

La investigación del 27 de noviembre encontró doce contenedores `distinguished_kind=32` en una base de nano 6G escrita por iTunes. Los miembros estaban en `item_to_container`, con hasta cien canciones por mezcla; `container_seed` estaba vacía. Es evidencia del formato de **esa muestra**, sin probar por sí sola la conducta de todos los firmwares.

De ahí surgieron dos hipótesis: **H1**, reproducir dentro de los miembros del contenedor; **H2**, usarlos como semillas y continuar por el grafo. Las simulaciones del proyecto conservan ambas lecturas. La reproducción en Sustain usa secuencia anclada; para el aparato se preparan miembros y grafo. Una base SQLite íntegra no puede decidir entre H1 y H2: hay que observar canciones reales en la pantalla y durante la escucha.

```mermaid
flowchart LR
    D[Definiciones y pertenencia] --> S[Hasta 30 semillas]
    H[Historial local] --> S
    G[Grafo Genius] --> S
    S --> F[Simulación libre H2]
    S --> A[Simulación anclada H1]
    F --> E[Selección voraz de hasta 12]
    A --> Q[Secuencia local de hasta 50]
    E --> C[Miembros hasta 100, poda al dispositivo]
    C --> V[Validar estructura y después firmware]
```

## Generar definiciones, sin inventar grupos vacíos

`Contexto::definiciones(minimo)` utiliza ids presentes en el motor, historial disponible y un reloj explícito. La interfaz llama con **mínimo 20 miembros** y después exige al menos dos semillas. No hay un mínimo global como «mil canciones»: una biblioteca pequeña puede no producir ninguna definición útil o tener poca variedad para el espaciado.

| Tipo y clave | Pertenencia y límites efectivos |
|---|---|
| Escena, `escena:<tag>` | Tags top 3 por canción; peso dividido entre el mayor de esa pista. Hasta 24 escenas candidatas, priorizadas por número de miembros, excluyendo tags geográficos, idiomas y etiquetas vagas. |
| Género, `genero:<género>` | Coincidencia exacta del género preparado, pertenencia 1. |
| Idioma, `idioma:<idioma>` | Idioma conocido, pertenencia 1. |
| Época, `epoca:<década>:<idioma>` | Año mayor que 1900 agrupado por década **dentro de un idioma**. |
| Energía, `energia:alta/baja` | Sexto superior o inferior de pistas con energía calculable, pertenencia 1. |
| Artista, `artista:<principal>` | Artista propio 1; similares Last.fm al menos `.25`, pertenencia limitada a `.9`. Hasta diez artistas elegidos por afinidad acumulada, con al menos cinco canciones propias. |
| Favoritas | Afinidad positiva desde el corte del 10 % superior, con empates incluidos; pertenencia igual a afinidad. |
| Fuera de tu rutina | `1 <= plays <= max(p30,2)`, `skips <= plays`, cercanía a favoritas al menos `1.5`; pertenencia `min(cercanía/6,1)`. |
| En el olvido | `plays >= max(p90,3)`, última reproducción hace al menos 120 días; pertenencia `min(plays/(3×p90),1)` usando el p90 ya limitado. |
| Dale otra oportunidad | Hasta una reproducción, cero saltos y cercanía al menos `1`; pertenencia `min(cercanía/4,1)`. |
| Recién llegadas | Fecha agregada dentro de 21 días; si no alcanza el mínimo, **reemplaza** el conjunto por las `minimo` más recientes con fecha conocida. |
| Tu semana musical | Peso por artista y por sus dos tags principales desde reproducciones semanales y última reproducción dentro de siete días; pertenencia `max(artista_normalizado,.6×escena_normalizada)`, aceptada desde `.3`. |
| Etapas | Cohortes de canciones escuchadas por fecha agregada, acumuladas por años aproximados; se busca al menos `max(minimo,60)` y se excluye un grupo mayor que la cuarta parte de la biblioteca. El último grupo aún pasa por el mínimo general. |

Las fechas son números Unix. El cálculo de años de etapas aproxima un año como `365.25` días desde 1970; no es un calendario civil exacto. Una importación masiva puede producir fechas recientes que no representen descubrimientos musicales, y los relojes adelantados pueden alterar ventanas. La interfaz actual pone `semana=0` al construir el historial: allí «Tu semana» depende principalmente de la última reproducción; el exportador de historial permite más información.

La energía usa las dimensiones de `z`:

```text
energía = (z0 + z2 + .5×z5 + z8 - .5×z7) / 4
```

El denominador `4` vale si todas están presentes; de lo contrario se divide por la suma de los valores absolutos de los pesos disponibles. Son sonoridad, ataques, agudos, log-tempo y carácter tonal, no una clasificación emocional entrenada. Tener energía alta no implica que una canción sea alegre.

### Nombres estables y duplicación de conceptos

La clave produce un id FNV-1a de 64 bits (`id_estable`); los nombres de género y escena se traducen mediante una tabla y reglas de capitalización. «Regenerar» cambia la variante, no la clave, el id ni el nombre. Los nombres de artista se eligen por frecuencia del texto visible, evitando variantes de colaboración cuando es posible.

Una escena se descarta si su nombre coincide con un género o si:

```text
2 × |escena ∩ género| / (|escena| + |género|) > 0.6
```

Esto es el coeficiente de **Dice**, aunque una nota histórica lo llamaba Jaccard. El Jaccard verdadero sí se utiliza más adelante al comparar canciones alcanzadas por mezclas. Distinguir ambas fórmulas importa porque dan resultados distintos para los mismos conjuntos.

## Afinidad personal y elección de semillas

El motor por canción no premia los éxitos más reproducidos; las mezclas personales sí necesitan una noción de gusto. `afinidad` calcula:

```text
E = min(estrellas,5)/5
P = ln(1+max(plays,0)) / ln(2+max_plays)
S = max(skips,0) / max(plays+skips,1)
R = exp(-max(ahora-última,0)/(180×86400)), o 0 si falta última
base = .4×E + .35×P si tiene estrellas; en otro caso .75×P
afinidad = clamp(base + .25×R - .3×S, 0, 1)
```

Aquí `max_plays` se calcula sobre el historial incorporado al contexto. Sin historial, la afinidad es cero, no un gusto inferido. La cercanía a favoritas suma `1/(1+posición/8)` por cada aparición en las candidatas de las canciones del décimo superior. La centralidad cuenta cuántas aristas entran a cada canción.

Para cada miembro con al menos dos candidatas, `semillas` puntúa:

```text
peso = pertenencia × gusto × (0.05+interior)^2 × (0.6+0.4×centralidad)
interior = candidatas que pertenecen / total de candidatas
centralidad = grado de entrada / mayor grado entre miembros (al menos 1)
gusto = 0.5+afinidad en mezclas de identidad y etapas; 1 en las otras
```

Se ordena de forma descendente, con id ascendente en empates, y se toman hasta **30 semillas**, máximo **3 por artista principal**; en la mezcla del propio artista se permiten **10** de ese principal. Esta cuenta por principal difiere del filtro por todos los colaboradores del motor por canción.

Con variante positiva se remuestrea sin reemplazo un grupo de hasta `3×n` candidatas, ponderado por esas puntuaciones con piso `1e-6`. Cambia la selección de semillas manteniendo la identidad. Una mezcla pequeña puede cambiar poco o nada; regenerar no promete descubrir música que no está en la biblioteca.

### Ejemplo ficticio: por qué gana una semilla interior

En una definición «Rock de cristal», dos candidatas tienen pertenencia `1`, afinidad `.4` y centralidad normalizada `.5`. Una tiene ocho de diez relaciones dentro del grupo; la otra solo dos. Es mezcla de identidad, por lo que `gusto=.9`:

```text
semilla interior: 1×.9×(.05+.8)^2×(.6+.4×.5) = .5202
semilla exterior: 1×.9×(.05+.2)^2×(.6+.4×.5) = .045
```

La primera pesa `11.56` veces más. No basta con que la propia canción pertenezca: interesa que sus vecinas también permanezcan en la escena. Esta es una de las pocas maneras de influir en un firmware que continúa por el grafo sin conocer nuestra regla de pertenencia.

## Simular, escuchar y escoger doce

`construir` simula **40 tandas de 10** tanto libres como ancladas. Mide retención de las posiciones posteriores a la semilla, puntuación media entre vecinas, afinidad, alcance de canciones únicas y largo medio. Para la secuencia local intenta llegar a **50** canciones con tandas ancladas, sin repetir ids entre tandas. Hace como máximo `largo×2` intentos, así que puede quedarse corta. El mosaico toma hasta cuatro semillas de álbumes distintos.

Una mezcla es apta para el iPod si tiene al menos dos semillas y, para los seis tipos de identidad, retención libre de al menos **`.30`**. Los tipos de conducta se evalúan por sus semillas y coherencia, sin exigir esa retención temática. Fijar una mezcla no evita este control.

`elegir` excluye claves quitadas, incorpora primero las fijadas aptas y completa vorazmente hasta el cupo `12`. Normaliza coherencia, retención y afinidad al rango de candidatas —si no hay rango, `.5`— y calcula:

```text
objetivo = .25×cobertura_nueva
         + .25×calidad
         + .25×afinidad_normalizada
         + .75×(1 - máximo_Jaccard_con_elegidas - .3×elegidas_del_mismo_tipo)
```

`cobertura_nueva` divide las canciones nuevas alcanzadas por el mayor alcance de una candidata. Para identidad, `calidad` promedia retención y coherencia normalizadas; para conducta usa coherencia. Jaccard compara los conjuntos de canciones **sonadas en la simulación libre**, no solo las semillas ni las definiciones. El empate se resuelve por clave. Los pesos no tienen que sumar uno: expresan un objetivo de selección, no probabilidades.

Conjuntos sonados ficticios `{1,2,3,4}` y `{3,4,5,6}` tienen Jaccard `2/6=1/3`; el componente de diversidad, si son de tipos distintos, aporta `.75×(1-1/3)=.5`. Si ya hay otra mezcla del mismo tipo, baja a `.75×(1-1/3-.3)=.275`. Puede seguir ganando si aporta suficientes canciones o coherencia; no existe una prohibición rígida de parecido entre las doce finales.

## Fijar, quitar, regenerar y conservar el cálculo

La cuadrícula ofrece mosaico, nombre, tipo e indicación de selección para el iPod. Reproducir usa la secuencia anclada; fijar prioriza la clave, quitar la excluye de la selección y regenerar aumenta su variante. Las preferencias persisten en `genius-mixes.json`.

`genius_mixes_dialog.rs` guarda una caché de siete días con firma del tamaño y modificación de `genius-datos.json`, número de pistas y preferencias. No incluye cada cambio de estrellas o última reproducción en esa firma: una edición estadística puede tardar en reflejarse si no provoca invalidación. Al terminar una actualización de Genius se invalida la memoria. Calcular las mezclas corre fuera del hilo GTK; guardar una caché mejora la apertura posterior, pero no convierte la primera evaluación en gratuita.

La selección se escribe en `genius-mixes-seleccion.json`: clave, id hexadecimal, nombre, descripción de hasta tres artistas separados por `,,,`, semillas y miembros. Los miembros son la unión ordenada y sin repetidos de semillas más secuencia, limitada a **100**. Con los límites actuales de 30 semillas y 50 canciones suele haber como máximo 80 antes de solapamientos; cien es el tope de exportación, no el tamaño que se garantiza generar.

## Preparar el iPod: presencia, cupos y afinidad

`ipod_genius::load_from` solo carga el grafo si existen el seguro `activo`, las tablas, ids y CUID válidos. `mixes-activo` habilita además las mezclas. No basta con generar la cuadrícula. El adaptador prefiere miembros y acepta semillas como alternativa para selecciones antiguas.

`app_runtime/src/device_sync.rs::build_worker_sync_request` retira los ids Genius y los miembros de mezclas correspondientes a audiolibros. Después `device_sync::ipod_library` cruza miembros con las pistas que se publicarán, exige Genius id, elimina duplicados, limita a cien y exige **10 miembros presentes** por mezcla. Es un umbral distinto del mínimo de veinte para la definición local y de las dos semillas para la selección. Classic usa `mhyp` tipo distinguido `32`, MHOD de nombre y descripción; nano añade contenedores Kind-32 y sus relaciones en SQLite. El shuffle no ejecuta Genius nativo: una secuencia guardada como lista normal puede viajar allí congelada.

El grafo también debe reducirse. Recortar primero a 32 en la biblioteca completa puede dejar casi vacía la lista de un nano con un subconjunto pequeño. Por eso el exportador conserva reserva profunda y transporta `sustain_cupos` y `sustain_afines`; la poda **filtra presentes antes del corte**.

En `genius_poda::podar`, biblioteca parcial significa exactamente:

```text
faltantes × 10 > total_de_genius_metadata
```

Es decir, **más del 10 %** ausente; una sola canción ausente no activa necesariamente el modo parcial. Esta condición del código prevalece sobre la frase más estricta de una nota histórica.

Para el modo parcial, cada relación debe certificar género conocido compatible, escena —incluidos colaboradores— de al menos `max(.06,compat)` y puntuación mínima `.45`. Last.fm o compartir artista no eluden esos requisitos. Se aplican después los cupos y se conservan **15 a 25** candidatas presentes por semilla. Con catorce o menos se elimina la fila de similitudes y se ajusta el mínimo nativo a `15`, en vez de rellenar con canciones ajenas. Una exportación antigua sin afinidades certificadas debe regenerarse.

El modo completo conserva hasta `32` y el mínimo anterior `10`. Las tablas auxiliares propias se eliminan antes de publicar. Conservar un Genius id en metadatos no implica conservar una fila de similitudes utilizable: eso explica por qué una pista puede no ofrecer Genius después de una poda correcta.

Estas reglas mejoran candidatos, pero **no seleccionan nuevamente las doce definiciones sobre el subconjunto del aparato**: la sincronización filtra una selección ya calculada. Una mezcla puede desaparecer por no alcanzar diez miembros. Tampoco el firmware recibe nuestra fórmula de energía, recencia o gusto como una regla que pueda reevaluar.

## Traer listas que el aparato guardó

`herramientas-ipod/genius_listas_ipod.py::leer` interpreta `GeniusPlaylist_*.plist`: nombre, `seedTrackPersistentID` y `trackPersistentIDs`. En catálogos escritos por el proyecto se comprobó que esos ids persistentes corresponden a ids locales; esa correspondencia no se debe asumir para cualquier biblioteca ajena.

`--comparar` lee las listas y calcula coincidencias con variantes del motor. `--importar` exige Sustain cerrado, respalda la base y crea o reemplaza listas estáticas en **Genius del iPod**, conservando el orden y reportando pistas faltantes. No escribe el iPod. No es una importación automática de todos los cambios del firmware ni convierte la lista guardada en mezcla regenerable.

## Qué se midió y qué sigue abierto

La evaluación inicial del 27 de noviembre, con 4,688 pistas en el motor y 40 tandas de diez por mezcla, calibró 624 combinaciones de pesos. La selección `.25/.25/.25/.75` alcanzó cobertura `26.9 %`, retención `0.92` y distinción `0.96` en aquel experimento. Son resultados de una biblioteca y de un objetivo sustituto, no una evaluación humana independiente ni una comparación universal contra iTunes.

Experimentos posteriores mostraron que congelar semillas antiguas al cambiar el grafo distorsiona la retención. Al recalcular semillas y contenedores con los datos Paso A, v2 final dio H2 `0.411`, frente a `0.371` del prototipo v3. La adopción de v2 final mejorado registró `0.396`. No hay que mezclar esas cifras con el `0.92` inicial: cambiaron datos, selección y definición de la medida.

Los ensayos sobre las bases reales de Classic y nano verificaron contenedores, miembros, ids y similares presentes. Las correcciones eliminaron relaciones a música ausente que antes podían producir filas de `0:00`. El registro del 2 de diciembre informa doce mezclas escritas y nuevas reservas; el del 3 confirma listas Genius por canción guardadas en los aparatos. Ninguno completa la prueba de **visualización y reproducción de todas las mezclas**, ni decide H1/H2 para cada firmware actualizado.

La prueba física propuesta requiere, con respaldo y datos preparados: abrir Música → Mezclas Genius; contar las esperadas; comprobar mosaicos; reproducir varias; anotar diez canciones por mezcla, vacías, artistas contiguos y pertenencia; salir, volver y reiniciar. Al reconectar se leen contadores y listas nuevas antes de sincronizar. Un `integrity_check` correcto y cien miembros válidos no permiten contestar esas preguntas desde la computadora.

Las pruebas automáticas de `mixes.rs` cubren claves estables, definiciones deterministas, respaldo a altas recientes, retención anclada, regeneración, selección y exclusiones. `ipod/src/genius_poda.rs` cubre límites `14/15/25/30`, compresión, cupos, reservas y eliminación de auxiliares. Las pruebas de sincronización inspeccionan el formato publicado. Son niveles de evidencia distintos y se conservan así en la [matriz](../compatibilidad.md).

## Referencias de implementación y evidencia

- `crates/genius/src/mixes.rs`: `Definicion`, `Historial`, `Contexto::{new,definiciones,semillas,simular,secuencia,construir}`, `afinidad`, `elegir`, `apto_classic`.
- `crates/ui_gtk/src/genius_mixes_dialog.rs`: `historial`, `firma`, `calcular`, preferencias y cuadrícula.
- `crates/app_runtime/src/ipod_genius.rs`: `load_from`, `load_mixes`; `crates/device_sync/src/ipod_library.rs`: `genius_presente`, `MIN_MIX_TRACKS` y preparación del catálogo.
- `crates/ipod/src/genius_poda.rs`: `podar`; `crates/ipod/src/itunesdb.rs`: `write_genius_mix`; `crates/ipod/src/nano.rs`: `databases`.
- `herramientas-ipod/genius_exportar.py`, `genius_listas_ipod.py`, `genius_mixes_aparato.py`, `genius_historial.py`, `genius_evaluar_v3.py`; `crates/genius/examples/mixes_experimento.rs`.

La evidencia histórica utilizada procede de `GENIUS-MIXES.md`, `GENIUS-NOTAS-PARA-V3.md`, `GENIUS-V3-PROPUESTA.md`, `PRUEBA-GENIUS-CLASSIC.md`, `GENIUS-LISTAS-3dic.md` y los registros de cupos y adopción. Se tomaron sus condiciones y resultados técnicos sin publicar bibliotecas ni identificadores personales.
