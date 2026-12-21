# Qué demuestra una prueba

Un «todo pasó» puede significar muchas cosas: que una función devolvió el valor esperado, que GTK pudo dibujar una ventana virtual o que un iPod reprodujo una copia. Para un gestor que administra música e historia de escucha, mezclar esas categorías es peligroso. Las pruebas necesitan un alcance tan claro como sus aserciones.

Sustain ya tenía pruebas de dominio, servicios, SQLite, análisis, widgets y fuzzing. La evolución Sustain300e añadió regresiones para migraciones, medios, transiciones y dispositivos, entre otras. Este capítulo usa el árbol `ebbc307`; los resultados históricos conservan su fecha y no se presentan como ejecuciones de esa revisión.

## Un inventario verificable

El recuento estático del 8 de diciembre de 2026 encontró **2 731 declaraciones de prueba** en los 28 miembros del espacio de trabajo. Se recorrieron archivos `.rs` de `crates/` y `xtask/`, excluyendo `target`, y se contaron atributos de línea `#[test]`, `#[tokio::test]`, `#[gtk::test]` y `#[rstest]`, con posibles parámetros. En este árbol, el recuento corresponde a atributos `#[test]`. También se encontraron 12 atributos `#[ignore...]`.

Este es un censo de fuentes, **no 2 731 pruebas aprobadas**. No incluye doctests ni los dos objetivos (*targets*) del espacio de trabajo separado `fuzz/`; las condiciones de compilación, los saltos internos y el arnés determinan qué se ejecuta realmente. Una función auxiliar que recorre todas las versiones de esquema es una prueba declarada con muchos casos, no 47 pruebas separadas.

| Miembro | Declaraciones | Atributos ignore |
|---|---:|---:|
| analysis | 104 | 0 |
| analysis_bench | 73 | 0 |
| app | 41 | 0 |
| app_runtime | 651 | 1 |
| artwork | 12 | 0 |
| cd_import | 11 | 0 |
| chromecast | 9 | 0 |
| desktop | 18 | 2 |
| device_mtp | 7 | 3 |
| device_sync | 142 | 0 |
| domain | 316 | 0 |
| dsp | 66 | 0 |
| genius | 16 | 0 |
| hashab | 1 | 0 |
| i18n | 3 | 0 |
| ipod | 85 | 1 |
| ipod_games | 24 | 3 |
| library_store | 188 | 0 |
| metadata | 141 | 0 |
| metadata_remote | 91 | 0 |
| pioneer | 61 | 0 |
| playback | 22 | 1 |
| profiler | 4 | 0 |
| search | 18 | 0 |
| settings | 32 | 0 |
| smart_shuffle | 39 | 0 |
| ui_gtk | 548 | 1 |
| xtask | 8 | 0 |
| **Total** | **2 731** | **12** |

Para reproducir el censo con Python 3.11 o posterior, desde la raíz del repositorio:

```python
import pathlib, re, tomllib

root = pathlib.Path('.')
workspace = tomllib.loads((root / 'Cargo.toml').read_text())['workspace']
pattern = re.compile(
    r'^\s*#\[(?:test|tokio::test|gtk::test|rstest)(?:\([^\r\n]*\))?\]',
    re.M,
)
total = 0
for member in workspace['members']:
    count = sum(len(pattern.findall(p.read_text(encoding='utf-8')))
                for p in (root / member).rglob('*.rs')
                if 'target' not in p.parts)
    print(member, count)
    total += count
print('Declaraciones:', total)
```

El listado del arnés (`cargo test --workspace --locked -- --list`) responde otra pregunta: qué pruebas y doctests registra esa compilación. Ejecutarlo en el entorno Debian con sus dependencias evita contar como ausencia un fallo de enlace en otra plataforma.

## Una pirámide con fronteras explícitas

| Tipo | Qué demuestra | Qué queda fuera |
|---|---|---|
| Dominio | Reglas, límites, cola, estadísticas y validaciones con entradas controladas | Widgets, disco y firmware |
| SQLite | Persistencia, transacciones, claves foráneas y migraciones de casos sembrados | Estado real no representado y fallas físicas del medio |
| Servicios integrados | Contratos entre runtime, store, archivos temporales y backends | Comportamiento de todos los servicios externos |
| Audio sintético | Decodificación y procesamiento medibles con salida simulada | Escucha, salida analógica y todos los códecs |
| GTK/Xvfb | Estado de widgets, geometría y eventos en X11 virtual | Wayland real, dedo, escalado y percepción |
| Bases iPod simuladas | Registros, referencias y recuperación frente a errores inyectados | Firmware y desconexión USB real |
| Prueba física | Comportamiento observado en un aparato y condiciones concretas | Modelos y escenarios no ensayados |

Las pruebas llamadas unitarias pueden abrir SQLite en memoria o crear un pipeline. La etiqueta importa menos que declarar las dependencias y las observaciones. Una prueba de integración con un proveedor simulado valida el protocolo que creemos que usa; no confirma que el servicio público siga respondiendo igual mañana.

## Bibliotecas sintéticas y bases simuladas

Una biblioteca ficticia permite variar ids, Unicode, rutas no UTF-8, miembros repetidos de listas, fechas vacías y estrellas sin publicar la colección de nadie. `test_store.rs`, backends en memoria y relojes inyectados hacen controlables situaciones que con música real serían difíciles de repetir. El audio se genera con tonos o fuentes de prueba y se escribe en directorios temporales.

`migration_regression_tests.rs` crea una base por versión mediante el prefijo del registro de migraciones, agrega únicamente campos disponibles en esa versión y compara después de actualizar. La versión actual es 46: la creación vacía y los orígenes 1…46 forman el rango de la matriz. Se comprueban `user_version`, integridad, claves foráneas e idempotencia al volver a abrir o aplicar pasos.

La matriz no se limita a «abre sin fallar»: conserva filas representativas, listas, opciones y estadísticas. Las transformaciones deliberadas —BPM, fechas, invalidación de cachés— tienen pruebas específicas. Una referencia independiente del esquema Sustain 0.10.2, versión 26, evita que toda la comprobación dependa de generar el pasado con el mismo registro actual.

Las huellas de migraciones publicadas y de pasos Rust detectan cambios retrospectivos. Regenerar la huella después de editar un paso antiguo haría callar la alarma, pero no repararía las bases que ya lo ejecutaron. Se agrega una migración nueva y se prueba la actualización.

Ejemplo ficticio: sembrar id 17 con cuatro estrellas, veinte reproducciones y dos apariciones en una lista; actualizar; exigir mismos valores y posiciones; ejecutar de nuevo y exigir el mismo resultado. Demuestra conservación de ese caso. No demuestra que una base cualquiera, parcialmente corrupta, vaya a repararse sola.

## GTK: esperar una condición, no una corazonada

GTK debe inicializarse una vez y usarse desde su hilo. `test_support::with_gtk` mantiene un hilo dedicado y envía trabajos por canal; los casos de widgets se ejecutan allí, mientras las pruebas sin GTK conservan paralelismo. Si GTK no logra inicializarse, algunos auxiliares omiten las aserciones de widgets. Por eso ejecutar sin pantalla gráfica (*display*) y ver verde puede ser evidencia insuficiente.

Se usa Xvfb con backend X11 explícito y renderizador Cairo:

```bash
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo \
  xvfb-run -a cargo test --workspace --locked --no-fail-fast
```

Vaciar una cola GLib no garantiza que haya ocurrido un fotograma. Una prueba de redimensionado esperaba 200 ms y podía observar geometría incompleta. `wait_until` tiene un plazo de diez segundos como límite de bloqueo; `wait_for_layout` exige geometría válida e idéntica durante tres fotogramas distintos. No espera diez segundos cuando la condición ya se cumplió.

El informe histórico de esa corrección registró **0/20 suites fallidas antes y 0/20 después**, bajo carga y con Xvfb independientes; cada suite final tuvo 496 aprobadas y una ignorada en aquella versión. No se reprodujo el fallo original, así que no se atribuye una reducción estadística. También hubo dos errores de rustdoc al coincidir con empaquetado sobre los mismos artefactos; se repitió sin ese conflicto y se separaron de las aserciones GTK. El libro conserva esa distinción.

## Una carrera que Rust no podía impedir solo

El 29 de noviembre, una campaña de reproducción sintética bajo carga terminó con **28 suites correctas y dos cierres anormales de 30**. Una salida mostró registro duplicado de `GstIirEqualizerBand`; otra informó un fallo nativo sin traza suficiente para atribuir la causa con certeza. No se inventó una única aserción fallida: murió el proceso.

La creación concurrente de `equalizer-nbands` podía competir en el registro de tipos del plugin GStreamer usado. La corrección serializa solo esa construcción. `concurrent_services_construct_all_equalizer_bands` lanza ocho hilos con barrera y contextos GLib propios, crea backends y verifica bandas y frecuencias.

El registro posterior conserva **30/30 suites correctas**, 19 aprobadas por suite en esa revisión, es decir, 570 ejecuciones aprobadas. Eso respalda la corrección bajo aquellas condiciones; no demuestra imposibilidad matemática de cualquier cierre nativo. El código actual tiene más pruebas y el número histórico no debe sustituir el censo de esta edición.

## Regresiones de dispositivos sin escribir un aparato real

`DisconnectingIpod` inyecta `BrokenPipe` en transportes sobre directorios temporales y deja archivos parciales. Los casos cubren copia de audio y publicación de catálogos de Classic, nano y shuffle, además de carátulas y Genius donde corresponde. Se comprueban recuperación, temporales propios y archivos ajenos intactos. Las regresiones de juegos protegen rutas y archivos de autorización.

Estas simulaciones reproducen errores de operaciones concretas; no simulan con fidelidad eléctrica una extracción USB, la caché del controlador o todas las decisiones del firmware. Una base estructuralmente válida puede no aparecer bien en el menú del aparato. La validación física conserva su propio registro y no se cierra porque pasó la simulación.

## Formato, lints, documentación y fuzzing

`cargo fmt --all -- --check` verifica formato; Clippy busca errores y patrones problemáticos; ninguno reproduce música. La puerta de verificación (*gate*) documentada incluye:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
GDK_BACKEND=x11 GDK_DISABLE=gl GSK_RENDERER=cairo \
  xvfb-run -a cargo test --workspace --locked --no-fail-fast
RUSTDOCFLAGS="-D warnings" \
  cargo doc --workspace --locked --no-deps --document-private-items
```

Los catálogos gettext tienen comprobaciones de extracción y traducción; los cambios de interfaz deben pasar por ellas. El formato del código y la generación del libro son verificaciones diferentes. Un problema preexistente de Clippy se registra y no se disfraza como «limpio» porque solo se editó Markdown.

`fuzz/` es un espacio de trabajo separado con dos objetivos (*targets*): `managed_path_plan` somete el planificador de rutas a entradas hostiles y `sqlite_track_roundtrip` comprueba la ida y vuelta de metadatos y rutas. Se compilan y ejecutan con nightly y `cargo-fuzz`; no forman parte de `cargo test --workspace`.

```bash
cargo +nightly fuzz run managed_path_plan -- \
  -max_total_time=1800 -timeout=5 -max_len=65536
cargo +nightly fuzz run sqlite_track_roundtrip -- \
  -max_total_time=1800 -timeout=5 -max_len=131072
```

Son ejemplos de campañas acotadas, no resultados ejecutados para este libro. Un hallazgo debe reproducirse y minimizarse antes de convertirse en regresión determinista. Ninguna campaña finita demuestra ausencia de fallos en todas las entradas posibles.

## Estado de la verificación de esta edición

<!-- verificacion-edicion -->

No se accedió a música, bases de usuario ni dispositivos para escribir estos capítulos. Las cifras históricas de las dos incidencias proceden de informes internos de carga de GTK y reproducción intermitente; se extrajeron resultados y condiciones sin copiar rutas privadas. Las mediciones físicas de recursos se detallan en [rendimiento](16-rendimiento.md). No se considera que una observación por minuto descarte todos los cortes de audio posibles entre muestras.

## Referencias al código

- `crates/domain/src/*_tests.rs` y módulos de prueba: reglas y estados.
- `crates/app_runtime/src/{test_store,test_artwork,test_waveforms}.rs`: servicios y datos de ensayo.
- `crates/library_store/src/{migrations,migration_regression_tests}.rs` y `crates/library_store/tests/fixtures/`: actualización y referencias independientes.
- `crates/ui_gtk/src/{test_support,track_table}.rs`: `with_gtk`, `wait_until`, `wait_for_layout`.
- `crates/playback/src/{lib,transitions,visualizer}.rs`: audio sintético y concurrencia.
- `crates/device_sync/src/tests/{ipod,ipod_disconnections}.rs`: serialización, juegos y errores de transporte.
- `fuzz/fuzz_targets/{managed_path_plan,sqlite_track_roundtrip}.rs`: entradas adversas fuera de la suite normal.
