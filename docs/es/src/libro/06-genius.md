# Genius: de una canción a una compañía razonable

Elegir una canción es fácil. Encontrarle veinticuatro compañeras sin que la tercera parezca llegada de otra fiesta exige algo más que ordenar por género. Ese fue el punto de partida: recuperar la experiencia de **Iniciar Genius**, actualizar la selección y guardarla, tanto en Linux como en un iPod desconectado.

Sustain-AFC separa tres trabajos: preparar conocimiento musical, puntuar relaciones y recorrer esas relaciones. El motor no consulta servidores mientras arma la lista. Su conocimiento puede incluir respuestas obtenidas antes de Last.fm, pero la decisión se toma en local. La generación de los datos sí puede requerir red; «sin Internet» describe la consulta posterior, no una biblioteca que mágicamente conoce a todos los artistas.

Este capítulo describe el árbol integrado en `master` hasta `ebbc307`, consultado el 8 de diciembre de 2026. La configuración generada por omisión es **v2 final mejorado**. Algunos comentarios antiguos todavía dicen «v2.1», pero el comentario no manda sobre `Config`, que se lee del JSON.

## Qué sabemos de Apple y qué construimos nosotros

Apple describe Genius como una función que usa información anónima de bibliotecas para formar listas y mezclas; no publica una especificación de sus pesos ni un algoritmo reproducible. Su documentación exige activar el servicio, conexión y cuenta para preparar Genius. Eso no significa que un iPod tenga que conectarse a Internet para recorrer el grafo que ya recibió. Fuente primaria: [Genius en iTunes](https://support.apple.com/en-lamr/guide/itunes/itns22073/windows).

La evaluación de Barrington, Oda y Lanckriet, *Smarter than Genius?* (ISMIR 2009), comparó recomendaciones con 185 participantes. Genius obtuvo el mejor resultado general entre los sistemas estudiados; al mostrar títulos y artistas, la similitud entre artistas explicaba su rendimiento. El trabajo no demuestra que nuestro motor iguale a Apple ni que cualquier híbrido de metadatos y audio lo haga. [Artículo original](https://archives.ismir.net/ismir2009/paper/000014.pdf).

Las notas históricas del proyecto también investigaron patentes y propuestas de filtrado colaborativo. Una patente describe mecanismos posibles, no acredita qué versión ejecutaba un servicio concreto. Por eso aquí no adjudicamos a Apple nuestra fórmula ni presentamos el supuesto algoritmo de sus servidores como un hecho observado.

Otra fuente de conocimiento fue la ingeniería inversa del **lado del dispositivo**: iOpenPod, Chikuma y Genius-Mix-Research documentan tablas y reglas que el firmware consume. El proyecto implementa su propio recorrido basado en esa descripción. La equivalencia de Rust con nuestro simulador Python se puede probar; la equivalencia universal con todos los firmwares de Apple, no. [iOpenPod](https://github.com/TheRealSavi/iOpenPod), [Chikuma](https://chikuma.ringum.net/architecture/genius/).

## La tubería completa

La distribución pública incluye los módulos necesarios en `tools/genius/`, instalados en `/usr/lib/sustain-afc/genius/`. `genius_actualizar.sh` coordina dos recolectores incrementales de Last.fm, `genius_datos.py` y `genius_exportar.py`. Importan `genius_motor2.py`, `genius_motor_v1.py` y `genius_config.py`; no necesitan herramientas privadas ni CSV personales. El inventario acompaña al código en `tools/genius/README.md`.

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
python3 -m unittest discover -s tools/genius/tests -v
cargo test -p sustain-genius --test cadena_publica --locked
```

Sin `--offline`, Last.fm recibe artistas y títulos por HTTPS con tu clave de `lastfm.json` o `LASTFM_API_KEY`. La caché evita repetir consultas ya resueltas. Con `--offline` no hay consultas ni se necesitan credenciales; se admiten caché vacía y pistas sin acústica. Las raíces siguen XDG e identidad. Los argumentos `--database`, `--data-dir`, `--config-dir` y `--cache-dir` permiten usar otra biblioteca y aislar pruebas; la app pasa sus rutas efectivas al trabajador. Solo se lee SQLite. Los resultados se generan en una carpeta temporal y cada archivo se publica por renombrado, con respaldo previo.

La integración automatizada crea una base SQLite ficticia y compara doce referencias Python con el lector y las decisiones de Rust. No es una prueba física de firmware. La preparación conserva los marcadores de activación y no escribe en dispositivos. Consulta el [manual](../manual/genius.md) para ver los comandos de usuario.

```mermaid
flowchart TD
    B[SQLite de la biblioteca: etiquetas, contadores y análisis] --> P[Preparación Python]
    L[Caché de similitudes y tags Last.fm] --> P
    P --> J[genius-datos.json: configuración y características]
    J --> R[Motor Rust]
    R --> C[Candidatas ordenadas por semilla]
    C --> S[Recorrido con diversidad y azar reproducible]
    S --> U[Diálogo, panel y listas guardadas]
    P --> E[Exportador del grafo nativo]
    E --> D[Poda según canciones presentes en el iPod]
    D --> I[Extras.itdb o Genius.itdb + catálogo]
```

Esta separación evita mezclar «suena parecido» con «sé escribir el formato binario». `crates/genius` no abre la biblioteca ni usa GTK: recibe datos. El exportador Python transforma relaciones en tablas nativas, y la sincronización decide cuáles siguen siendo válidas en cada aparato.

### Qué datos entran realmente

`tools/genius/genius_motor_v1.py::cargar` lee pistas no ausentes, excluye rutas terminadas en `.m4v` y combina `tracks` con `track_acoustics`. No es un filtro general de todos los tipos de medio. Las capas que muestran o exportan el resultado deben aplicar sus propias exclusiones: por ejemplo, el diálogo descarta audiolibros y la exportación de mezclas vuelve a excluirlos.

`tools/genius/genius_datos.py::main` exporta por pista:

| Campo | Uso real |
|---|---|
| `id` | Identificador local para volver a encontrar la canción. |
| `arts` | Participantes normalizados; diversidad y colaboraciones. |
| `pa`, `n_artist`, `nt` | Artista principal, nombre completo y título normalizados; búsqueda en relaciones Last.fm. |
| `alb` | Identidad normalizada del álbum y su artista; espaciado. |
| `obra`, `vtipo` | Duplicados de una grabación y tipo de versión. |
| `idioma`, `genre`, `year` | Castigo de idioma, familia de género y cercanía temporal. |
| `z` | Vector acústico normalizado, con componentes opcionales. |
| `tagv` | Escena musical de la canción, como vector de tags. |
| `simart`, `lf_can` | Similitudes direccionales de artistas y canciones desde la semilla. |
| `plays`, `skips` | Condición de penalización por saltos; no un premio a la popularidad. |

El archivo también lleva `familias`, `art_tags` y `config`. Las familias de género son conjuntos explícitos, no una taxonomía aprendida: por ejemplo, rock y metal pertenecen a la misma familia. Un género puede estar en más de un conjunto. Rust compara las cadenas preparadas sin traducirlas ni corregir su ortografía.

### Identidad antes que aritmética

Separar por `&` o por `feat.` ayuda a contar colaboradores, pero también puede confundir el nombre de un grupo con varios artistas. `MotorV21` consulta primero el nombre completo guardado en caché y usa el principal como alternativa. Contrasta los tags del artista con los tags de sus canciones: un coseno menor que `0.15` indica identidad dudosa y sustituye la escena del artista por la de sus canciones, descartando sus similares. Si solo hay tags de artista, comprueba la compatibilidad con la familia dominante de los géneros locales.

Para una canción con al menos dos tags propios se prefiere su vector; de lo contrario se usa la escena verificada del artista. También hay herencia de escena desde hasta ocho artistas similares y, en el **Paso A**, herencia entre canciones del mismo artista principal. Esta última promedia los vectores disponibles y vuelve a normalizarlos; excluye artistas vacíos y `variousartists`. Un artista ecléctico puede heredar una escena inadecuada: completar datos mejora la cobertura, pero no garantiza verdad musical.

Los tags no genéricos se ponderan con:

```text
peso(t) = (conteo(t) / 100) × ln(1 + N / (1 + df(t)))
tagv = pesos / norma_L2(pesos)
```

`N` y `df` proceden de la caché de tags utilizada por el preparador. El producto punto posterior equivale al coseno **porque los vectores ya están normalizados**; Rust no vuelve a normalizar un JSON arbitrario.

`version_limpia` evita tratar palabras de títulos ordinarios o ediciones comerciales como prueba de concierto o remix. Después recalcula las obras: título base, participante común, misma clase de versión y diferencia de duración de hasta tres segundos. Es una heurística de metadatos, sin identificación acústica de grabaciones. El motor Rust consume `obra`; no vuelve a deducirla.

## Las seis señales y sus pesos exactos

En `Motor::senales` y `puntuar_con`, la configuración vigente usa:

| Señal | Peso | Cálculo |
|---|---:|---|
| Acústica | `0.22` | `exp(-sqrt(sum((za-zb)^2)/n))` en dimensiones presentes en ambas pistas. |
| Last.fm canción | `0.25` | Valor de la relación desde la semilla a `pa + U+001F + nt` de la candidata. |
| Last.fm artista | `0.18` | `0.8` si comparten participante; si no, máximo entre relación al nombre completo y al principal de la candidata. |
| Escena | `0.25` | Producto punto de `tagv`. |
| Género | `0.05` | `1` si son iguales, `0.5` si comparten familia y `0` en otro caso. |
| Época | `0.05` | `exp(-((año_semilla-año_candidata)/8)^2)`. |

Con `dinamico=true`, solo votan las señales presentes con peso positivo:

```text
base(s,c) = sum(wj × señalj) / sum(wj de señales disponibles)
puntuación = base - versión - idioma - saltos
```

Una relación ausente en un mapa **no siempre significa señal ausente**. Si la semilla tiene un mapa Last.fm no vacío, una candidata que no aparece recibe `0`, con el peso incluido en el denominador. Si el mapa entero está vacío, la señal se omite. Compartir artista produce `0.8` incluso sin mapa. Género vacío o año ausente/cero omiten sus señales. Sin dimensiones acústicas comunes, acústica es `None`.

La configuración no dinámica, conservada para experimentos, suma pesos sin renormalizar y sustituye la acústica ausente por `0.4`; las otras ausencias valen cero. No es la receta por omisión.

Los castigos vigentes son:

- **Versión:** `0.15` si la candidata no es de estudio y su tipo difiere del de la semilla. Desde un concierto se admite estudio sin este castigo; desde estudio a concierto se castiga. No es una prohibición absoluta.
- **Idioma:** `0.10` si ambos idiomas son conocidos, distintos y `idioma="castigo"`. No obliga a que las primeras diez pistas compartan idioma.
- **Saltos:** `0.08` si `skips > plays && skips >= 2`. Una canción nueva sin reproducciones ni saltos no recibe castigo.

El resultado puede ser negativo; no se transforma en probabilidad ni se recorta a `[0,1]`. Las estrellas y el número de reproducciones no dan un bono en esta fórmula. Las estrellas sí intervienen en las **mezclas personales**, explicadas en el capítulo siguiente.

### El papel preciso de BPM y tonalidad

El vector `z` tiene nueve dimensiones: LUFS integrado, rango de sonoridad, ataques por segundo, proporciones de banda baja/media/alta, variación de banda baja, `tonalness` y logaritmo natural de BPM. Cada dimensión se estandariza con la media y la desviación poblacional de los valores disponibles; la desviación cero se sustituye por uno. El BPM proviene de `bpm_hundredths / 100` antes del logaritmo.

`tonalness` mide carácter tonal; **no** es la nota musical ni la rueda Camelot. La clave musical no participa en v2. El BPM forma parte de la distancia acústica, sin regla separada de compatibilidad armónica ni de tempo al doble o a la mitad. El DSP también sirve para volumen, pero medir LUFS para Sound Check no constituye una recomendación. Las ablaciones de la propuesta v3 no justificaron convertir el BPM o la tonalidad musical en criterio dominante de afinidad.

## De puntuaciones a candidatas

`puntajes_internos` recorre la biblioteca del motor y elimina la semilla, otra pista con el mismo título normalizado y participante común, y la misma obra cuando `obra=true`. Ordena por puntuación descendente y, en empate, por **id descendente**.

En colaboraciones, `escena_colaboracion` calcula, para cada colaborador con datos de la candidata, su mejor coincidencia con los participantes de la semilla; toma después el mínimo de esos mejores valores. El filtro usa el menor entre esa escena y la escena de la canción. Con `colab_estricta=true`, una escena de colaboración menor que `compat=0.06` se descarta salvo relación positiva **de canción** en Last.fm. La relación de artista no salva ese caso. Los colaboradores sin vector no pueden evaluarse, así que tampoco se inventa su incompatibilidad.

Después, `candidatas_con` aplica compatibilidad: una escena conocida menor que `0.06` queda fuera salvo relación directa (`lf_cancion > 0` o `lf_artista > 0.05`). La escena desconocida no equivale a cero y evita ese filtro; es una limitación relevante.

Se conserva una sola pista por obra y se cuentan **todos** los participantes. Cada artista ajeno tiene tope `2`. El de la semilla admite hasta `5` candidatas si el género es conocido y de la misma familia, y la escena no resulta incompatible; en otro caso admite `1`. La semilla no consume esos cupos. Se detiene en `k=32` o cuando no quedan candidatas.

Un detalle reproducible: el código registra la obra antes de comprobar el cupo de artista. Si esa candidata excede el cupo, otra copia posterior de su obra tampoco entra. No es una búsqueda global de la mejor combinación.

## El orden de escucha no es el orden de puntuación

`lista_variante_con` construye el grafo de la semilla y de sus primeras candidatas. `simular` empieza con la semilla, recorre el grupo en orden, evita ids vistos y obras ya marcadas, y exige inicialmente no repetir participante en las últimas `6` canciones ni álbum en las últimas `10`.

El generador `PyRandom` reproduce el azar de Python. Se inicializa con `abs(id_semilla) + variante × 1_000_003`, usando las operaciones con desbordamiento controlado del código. Al comienzo rechaza una candidata viable si `random() < 0.3`. Si no logra elegir, desactiva ese rechazo y reduce ambas distancias de una en una hasta `1`. Una vez relajadas, no se restablecen tras cada elección. Si ni así encuentra una pista, termina con una lista corta.

Cada elegida agrega sus candidatas al final del grupo. No se recalcula una puntuación global frente a toda la lista ni se optimiza cada transición acústica. `lista` usa variante cero; **Actualizar** cambia la variante. `tanda`, utilizada por las mezclas, puede recibir un grafo completo. Los álbumes ausentes también cuentan: en Rust dos valores `None` de `alb` son iguales, lo que puede forzar una relajación temprana.

## Ejemplo completo y calculable

Todos los nombres siguientes son ficticios. Para que la cuenta se pueda revisar a mano usamos **una sola dimensión acústica ya estandarizada**, admitida por el formato, en lugar de nueve. La fórmula, los pesos y los filtros son los reales. Todas las obras, artistas y álbumes son distintos; la semilla tiene id `1`.

| Id | Canción / artista | `z` | `tagv` | Género / año | Idioma / versión | Plays / skips |
|---|---|---:|---|---|---|---|
| 1 | Faro / Grupo A | `0` | rock:1 | rock / 2000 | es / estudio | 5 / 0 |
| 2 | Puente / Grupo B | `0` | rock:1 | rock / 2000 | es / estudio | 2 / 0 |
| 3 | Órbita / Grupo C | `ln(2)` | rock:0.8, alternativo:0.6 | metal / 2008 | en / estudio | 2 / 0 |
| 4 | Ciudad / Grupo D | `1` | rock:1 | rock / 2000 | es / remix | 0 / 2 |
| 5 | Duna / Grupo E | `0` | pop:1 | rock / 2000 | es / estudio | 0 / 0 |

`familias=[["rock","metal"]]`. Los mapas salientes de la semilla son `simart={b:0.4,c:0.2,d:0.1,e:0.05}` y `lf_can={b␟puente:0.6,c␟orbita:0.3}`; `␟` representa el separador U+001F. Los mapas de las otras pistas están vacíos; los nombres normalizados de artista son `a` a `e`. Los pesos disponibles para cada pareja suman `1`.

| Candidata | Acústica | LF canción | LF artista | Escena | Género | Época | Base ponderada | Castigos | Total |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2 | 1 | 0.6 | 0.4 | 1 | 1 | 1 | 0.792000 | 0 | **0.792000** |
| 3 | 0.5 | 0.3 | 0.2 | 0.8 | 0.5 | 0.367879 | 0.464394 | idioma:0.10 | **0.364394** |
| 4 | 0.367879 | 0 | 0.1 | 1 | 1 | 1 | 0.448933 | versión:0.15 + saltos:0.08 | **0.218933** |
| 5 | 1 | 0 | 0.05 | 0 | 1 | 1 | 0.329000 | 0 | **0.329000** |

Por ejemplo, para la pista 3:

```text
distancia = sqrt((0-ln(2))²) = ln(2)
acústica = exp(-ln(2)) = 0.5
época = exp(-((2000-2008)/8)²) = exp(-1)
base = .22×.5 + .25×.3 + .18×.2 + .25×.8 + .05×.5 + .05×exp(-1)
total = 0.464393972… - .10 = 0.364393972…
```

El orden de puntuaciones es `2,3,5,4`, pero la pista 5 tiene escena `0` y no tiene relación directa: `0.05` **no supera** `0.05`. Se elimina. Las candidatas definitivas de la semilla son `[2,3,4]`.

Con variante `0`, `PyRandom(1)` produce primero `0.134364…`, `0.847434…` y `0.763775…`. El primer valor rechaza temporalmente la pista 2; el segundo elige 3; en la siguiente vuelta el tercero elige 2. Las expansiones han agregado nuevas apariciones de 4 al grupo: el valor `0.255069…` rechaza su primera aparición viable, pero `0.495435…` acepta la siguiente en esa misma vuelta. No fue necesario relajar distancias para elegirla. El grupo puede contener ids repetidos, aunque `vistos` impide reproducirlos dos veces. Las expansiones no incorporan la pista 5 porque sigue teniendo escena incompatible sin relación directa. La lista al pedir 25 queda:

```text
[1, 3, 2, 4] = Faro → Órbita → Puente → Ciudad
```

Que tenga cuatro canciones es un resultado correcto para esta biblioteca diminuta. No se rellena con Duna para fingir que se alcanzó el tamaño pedido. Si se agrega una copia de Faro con el mismo título normalizado y participante, el filtro inicial la excluye; tampoco hace falta borrar el archivo para evitar recomendarlo.

## Cómo se usa en la interfaz

El menú de una canción abre **Iniciar Genius**. El diálogo permite `25/50/75/100`, Actualizar, Reproducir y Guardar. `with_motor` carga el JSON en otro hilo y lo conserva en memoria. `describe` cruza ids con la biblioteca actual, elimina ausentes y audiolibros. La disponibilidad exige una semilla utilizable y más de una pista en el resultado inicial. No promete rellenar los huecos que ese filtro quite.

Reproducir fija la cola ordenada y desactiva el aleatorio. Guardar crea una **lista normal**, con nombre único basado en la semilla: conserva esas canciones y ese orden, no una consulta viva que se regenere sola. Se sincroniza como cualquier lista estática. No hay que confundir esa lista con los datos nativos que habilitan Genius en el firmware.

El panel **Parecidas a esta** da prioridad a la canción en reproducción y usa la selección cuando no hay una. Pide una lista de `40`, separa hasta `5` del mismo artista y hasta `20` de otros. «Más de este artista» compara el texto visible exacto y puede completar con otras pistas de la biblioteca aunque no vinieran del motor. Por ello el panel completo no es un top de puntuaciones ni prueba que cada fila haya pasado por todos los filtros Genius. Recalcula en segundo plano y descarta respuestas de una generación anterior.

La actualización de datos tras altas reales agrupa cambios durante `45 s`, evita instancias simultáneas y trabaja con prioridad baja. Se difiere por sincronización, tareas de biblioteca, DSP o carga elevada; el exportador coopera con la pausa. Al finalizar se invalidan las cachés de motor y mezclas. El archivo nuevo se publica mediante reemplazo; esto no convierte varios archivos independientes en una transacción única.

## Evolución, integración y propuestas

La revisión de `git branch --merged master` incluye `codex/genius-propio`, `gemini/genius-v3`, `gemini/genius-v3-paso-a`, `codex/genius-cupos-poda`, `codex/genius-afines` y `codex/genius-dbus`. **Rama fusionada no significa función activada por omisión.**

| Etapa | Qué cambió | Estado comprobable |
|---|---|---|
| v1 | Pesos fijos: acústica `.28`, LF canción `.28`, LF artista `.21`, género `.17`, época `.06`; sustitutos para datos faltantes y penalizaciones propias. | Prototipo Python conservado para reproducir comparaciones. |
| v2 elegida | Escena con tags, pesos dinámicos, idioma como castigo durante toda la lista. | Evaluaciones de segunda ronda; reemplazó la regla estricta de las primeras diez. |
| v2 final | Obras, colaboraciones estrictas y versiones asimétricas. | Evaluación con 38 semillas nuevas y casos problema. |
| v2.1 | Identidad completa verificada y tags por canción; traducción Rust y azar equivalente. | `704c1fb`; no es simplemente aumentar un número de versión. |
| Propuesta v3 | Simetría Last.fm, dos saltos, corrección de hubs y selección MMR. | Prototipo integrado por `ee48ceb`, invocable desde código/ejemplo; los consumidores GTK vigentes llaman al motor v2. |
| Paso A | Limpieza de versiones, recálculo de obras, herencia intra-artista y exportación de saltos. | Integrado por `7e4c931`. |
| v2 final mejorado | Paso A + colaboraciones + castigo `.08` y actualización automática. | Adoptado por `2ad9106`; receta generada por omisión. |
| Cupos y afinidad parcial | Hasta cinco del propio artista bajo condiciones y reserva por dispositivo; después certificación estricta para bibliotecas parciales. | Integrados por `b28c7f4` y `1049a32`; detalles en el capítulo 7. |

`v3.rs::OpcionesV3` conserva pesos `.20/.24/.16/.24/.06/.05/.05` para acústica/canción/artista/escena/dos saltos/género/época. Sus valores iniciales incluyen relación inversa de canción `.70`, de artista `.85`, CSLS `alpha=.12, k=20`, y MMR semilla `.72`, anterior `.28`, diversidad `.14`, ventana `6`. No son los pesos de producción de la tabla anterior. No hay evidencia de una preferencia GTK que active de forma general este prototipo.

La propuesta encontró candidatos sin tags recomendados demasiadas veces, relaciones Last.fm unidireccionales y errores de clasificación de versiones. También encontró un límite de evaluación: la última fecha de reproducción de cada canción no reconstruye sesiones completas de escucha; usarla como verdad de coescucha inducía conclusiones débiles.

Con datos Paso A y las mismas 140 semillas, el informe de adopción registra escena media `0.510`, unas `0.07` pistas muy saltadas por lista frente a `0.41` sin castigo y retención H2 de mezclas `0.396`. Son simulaciones del corpus de evaluación, no probabilidades universales de satisfacción. El v3 completo mejoró algunos indicadores de *hubs* y continuidad, pero perdió otros de escena y coincidencia; por eso se conservó como experimento.

## Evidencia y límites

Los informes de segunda y tercera ronda midieron escena, cambios de idioma, versiones y diversidad con semillas de comparación y semillas nuevas. Parte de esas métricas usa los mismos tags que el motor: favorece a un sistema que los utiliza y no sustituye una evaluación auditiva independiente. El porcentaje de coincidencia con una lista histórica de iTunes tampoco mide por sí solo la calidad; puede desconocerse qué grafo y qué reloj usó el aparato.

Las pruebas de `crates/genius/src/lib.rs` cubren cupo propio, filtrado de escena, colaboración incompatible salvada únicamente por relación de canción, castigo de saltos y determinismo. `equivalencia_con_python` **retorna sin comprobar** si no recibe el archivo de referencias mediante su variable de entorno; una suite verde sin ese archivo no acredita equivalencia nueva. El registro inicial documentó doce referencias idénticas, incluido el azar.

La evidencia del 3 de diciembre registra cuatro listas nuevas del Classic con `24/25`, `24/25`, `23/25` y `23/25` coincidencias con la variante comparada «v2 final»; el nano obtuvo coincidencias menores por llevar un subconjunto. Esto confirma generación y guardado en esos aparatos bajo esas condiciones, sin probar todos los menús, todas las mezclas ni el comportamiento posterior a cada cambio de poda.

Quedan límites conocidos: datos de Last.fm erróneos o ausentes, idiomas inferidos, obras heurísticas, diferencias entre el grafo preparado y la biblioteca actual, deriva por expansión, variedad dependiente del tamaño del catálogo y una simulación que no certifica cada firmware. La [matriz de compatibilidad](../compatibilidad.md) conserva esas diferencias.

## Referencias para revisar la implementación

- `crates/genius/src/lib.rs`: `Config`, `Motor::senales`, `puntuar_con`, `puntajes_internos`, `candidatas_con`, `simular`, `afines_reserva`.
- `crates/genius/src/azar.rs`: `PyRandom`; `crates/genius/src/v3.rs`: `OpcionesV3`, `preparar_v3`, `lista_v3`.
- `crates/ui_gtk/src/genius_dialog.rs`: `with_motor`, `describe`, `can_start`, `open_genius_dialog`; `genius_sidebar.rs`: `compute`, `show`.
- `crates/app_runtime/src/genius_updater.rs` y `crates/ui_gtk/src/genius_updater.rs`: planificación e invalidación.
- `tools/genius/genius_motor_v1.py`, `genius_motor2.py::MotorV21`, `genius_datos.py`, `genius_exportar.py` y `tools/genius/tests/test_cadena.py`.

La trazabilidad editorial procede de `GENIUS.md`, `genius-evaluacion*.md`, `GENIUS-V3-PROPUESTA.md`, `GENIUS-NOTAS-PARA-V3.md`, el informe de adopción de v2 final mejorado y `GENIUS-LISTAS-3dic.md`. Son registros internos usados como evidencia; no necesitas sus datos personales para reproducir las fórmulas anteriores.
