# Juegos: conservar algo más que una carpeta

Los juegos Click Wheel plantean un problema distinto de la música. Que un paquete se copie sin errores no implica que aparezca en el menú, que su ejecutable esté autorizado o que recupere una partida. El proyecto tuvo que separar esos cuatro resultados y tratar las zonas de juegos como datos protegidos de cualquier sincronización musical.

Sustain-AFC administra una biblioteca local de paquetes y carpetas preparadas, instala y desinstala de forma controlada, respalda partidas y diagnostica autorización. No incorpora juegos, llaves, donantes ni firmware. Tampoco ejecuta en el PC binarios de un paquete ni modifica el firmware del iPod.

## IPG, manifiesto y datos persistentes

Un `.ipg` es un ZIP, con disposición plana o una carpeta superior única. El firmware consume el árbol instalado, no el ZIP original:

```text
iPod_Control/
  Games_RO/<GUID>/
    Manifest.plist
    Manifest.plist.p7b
    Executables/…
    Resources/…
    iTunesArtwork
  GameData_RW/…
  GameStats_WO/…
  iTunes/IC-Info.sidb
```

`Manifest.plist` declara GUID, nombre, versión y variantes de plataforma con sus rutas de ejecutable y carátula. El GUID del juego es un nombre hexadecimal de hasta ocho caracteres validado por `guid_valido`; no es el GUID FireWire del aparato. La firma PKCS#7 y los recursos se copian como datos opacos. El proyecto no los refirma.

`GameData_RW` contiene partidas y `GameStats_WO` estadísticas que el juego o el firmware escribe. Pueden sobrevivir a una desinstalación; perder el ejecutable y perder la partida son daños diferentes. `IC-Info.sidb` es el almacén de autorización asociado al dispositivo. Su presencia no demuestra que contenga la autorización que necesita un juego concreto.

Los ejecutables llevan archivos `.sinf` con referencias opacas de cuenta y material de protección. Los metadatos originales también pueden contener nombre del comprador y correo. El analizador no incorpora esos datos personales a las fichas: conserva solo los campos necesarios para inventario y compatibilidad. Copiar un paquete para uso local conserva su contenido original, por lo que ese paquete tampoco debe publicarse como archivo de prueba (*fixture*).

## Analizar un paquete sin confiar en él

`ipod_games::zip::Zip` implementa lectura acotada de métodos ZIP 0 y 8. Rechaza ZIP cifrado, ZIP64, entradas duplicadas incluso por mayúsculas/minúsculas y rutas absolutas, `..`, barras invertidas, controles y nombres incompatibles con FAT32. Los topes son 20,000 entradas, 512 MiB por archivo y 2 GiB en total; la detección de razón sospechosa usa `tamaño > comprimido×400 + 1 MiB`. Cada extracción verifica tamaño y CRC-32.

`paquete::Origen` admite además una carpeta ya preparada. Su recorrido rechaza enlaces simbólicos y aplica los mismos límites de nombres y tamaño; la copia comprueba que el tamaño no cambie. No posee el CRC de un ZIP ni convierte los resúmenes (*digests*) del manifiesto de Apple en una verificación criptográfica propia. La importación a la biblioteca local añade una huella SHA-256 de la carpeta y comprueba la copia.

La basura de empaquetado de macOS, como `.DS_Store` y `__MACOSX`, se excluye. Un archivo dañado no debe detener la importación de todos los demás: `Biblioteca::importar_carpeta` devuelve un resultado por origen.

## Biblioteca local y compatibilidad

`biblioteca::Biblioteca` conserva `juegos.json`, paquetes, preparados y carátulas extraídas. Deduplica por SHA-256 y distingue una nueva versión de un GUID existente de un duplicado exacto. La selección de mejor versión exige compatibilidad y compara componentes numéricos de versión. No basta ordenar «1.10» y «1.9» como texto.

`compat::veredicto` usa las plataformas del manifiesto y una correspondencia derivada de paquetes y documentación de terceros:

| Familia de juegos | Plataformas aceptadas por el código | Límite de la afirmación |
|---|---|---|
| video 5G/5.5G | 1 | Disponibilidad de ejecutable, sin ensayo físico propio de todos los juegos |
| Classic y nano 3G | 2 o 3 | La equivalencia viene de formatos y variantes; el ensayo físico propio fue en Classic 7G |
| nano 4G/5G | 4 | Paquetes con solo 2/3 quedan «dudosos», no confirmados |
| Familias sin juegos Click Wheel | Ninguna | No instala como si fueran un Classic |

La identidad usa `FamilyID`, `UpdaterFamilyID` y firmware de SysInfo/SysInfoExtended. Si no hay familia legible, la interfaz no supone Classic. La tabla `firmware_probado` representa versiones que la referencia iOpenPod investigó; no prueba que Sustain haya ejecutado juegos físicamente en cada una.

## Instalación: preparar primero, hacer visible al final

```mermaid
flowchart LR
    package[Paquete local] --> inspect[Validar y comprobar compatibilidad]
    inspect --> backup[Respaldar autorización y partidas en interfaz]
    backup --> staging[Copiar a preparación propia]
    staging --> verify[Verificar y escribir Manifest al final]
    verify --> publish[Renombrar a Games_RO / GUID]
    publish --> visible[Probar menú y ejecución en el iPod]
```

`operaciones::instalar` rechaza un juego ya instalado, uno sin `.sinf`, incompatibilidad y espacio insuficiente cuando el llamador proporciona la medida. Reserva el tamaño instalado más 16 MiB. La interfaz aporta identidad y las comprobaciones previas; llamar a la biblioteca con opciones vacías no demuestra que se haya respaldado ni identificado el aparato.

La preparación está en un directorio propio fuera de `Games_RO`. Cada archivo se copia y sincroniza; `Manifest.plist` se ordena al final. Solo después se renombra la carpeta completa a su destino definitivo. Si hay error o cancelación, se intenta retirar la preparación. Un corte abrupto puede dejar restos propios que `limpiar_preparacion` reconoce. Esa limpieza no autoriza a borrar otras carpetas de juegos.

El resultado `Instalado` indica archivos y bytes transferidos. **No significa «jugable».** La publicación por renombrado evita mostrar normalmente una instalación parcial, pero no sustituye una prueba de persistencia de hardware tras quitar alimentación. El código crea las carpetas generales de partidas si faltan; no rellena partidas ajenas.

## Desinstalación y recuperación

`desinstalar` respalda el juego y sus partidas con verificación SHA-256 antes de quitarlo. Guarda un diario de operación con el GUID, carpeta y respaldo; retira el manifiesto primero para que el menú deje de mostrar el juego y después su contenido de solo lectura. Las partidas quedan en el dispositivo.

Si la operación se corta, la ventana ofrece devolver lo que falta o terminar de quitar. `recuperar` verifica el respaldo completo antes de cualquiera de las dos rutas; si está dañado, no procede y mantiene el diario para otro intento. No confunde una carpeta invisible sin manifiesto con una instalación completa.

`respaldar` crea `respaldo-juegos.json` con tamaño y SHA-256 por archivo. `restaurar` verifica todos los archivos del respaldo antes de copiar; por omisión añade lo ausente, cuenta lo idéntico e informa conflictos sin reemplazarlos. Reemplazar diferencias es una opción explícita; nunca borra sobrantes. Puede restaurar byte a byte una autorización respaldada, pero no fabricarla ni adaptarla a otro aparato. La regla general de restauración musical excluye `IC-Info*`; una recuperación específica de juegos se revisa por separado.

Un ejemplo ficticio: «Laberinto de neón», GUID `AB123`, está instalado y tiene una partida. Desinstalarlo produce un respaldo verificado y retira `Games_RO/AB123`; la partida permanece. Si se corta tras retirar el manifiesto, «Devolverlo» recupera los archivos faltantes del respaldo y vuelve a hacer visible el juego. Si el respaldo falla su SHA-256, no se empieza a copiar ni borrar. Ningún dato de este ejemplo corresponde a una colección real.

## Autorización: diagnosticar no equivale a descifrar

`autorizacion::diagnosticar` informa familia, firmware, estado del catálogo y forma externa de `IC-Info.sidb`: tamaño, versión de sobre y una huella abreviada. Inspecciona qué cuentas requieren los `.sinf` de los juegos y puede comparar el contenido instalado con un catálogo local de referencia de iOpenPod. No revela las cuentas internas de `IC-Info.sidb` porque no lo descifra.

La interfaz puede respaldar bases y partidas y abrir iOpenPod para una intervención independiente. Sustain no contiene su códec de autorización ni copia tablas criptográficas o llaves. El registro de diagnóstico evita ids de cuenta y contenido de llaves, y abrevia la identidad del dispositivo.

Hay un límite operativo comprobado: en el ensayo histórico, abrir el iPod con iOpenPod 2.1.4 reescribió la base musical y apartó `Play Counts`, además de su trabajo de juegos. Por ello, invocar un programa externo no garantiza que solo cambie la autorización. Se necesitan estadísticas preservadas y un respaldo del catálogo antes de usarlo; después se verifica qué cambió.

## La lista de Phase

Phase usa música del iPod y necesita su lista especial. Una lista llamada exactamente `Phase` recibe en `itunesdb::write_playlist` la marca `mhyp+0x52 = 25`. Las mezclas Genius usan el valor 32 en su ruta, de modo que una función no pisa la marca de la otra. Es soporte de serialización; no demuestra que todos los juegos que referencian canciones conserven sus asociaciones tras reorganizar toda la biblioteca.

## Límites de distribución y uso

La licencia GPL del gestor cubre su código, no los juegos de Apple y de sus editores, sus recursos, firmware ni llaves de cuentas. La licencia abierta de una herramienta de preservación tampoco concede automáticamente permisos sobre los paquetes que pueda manejar. La documentación pública describe formatos y protección de datos; no incluye juegos ni instrucciones para obtener llaves ajenas.

La decisión de utilizar un respaldo o una herramienta externa debe respetar los derechos y autorizaciones aplicables. La capacidad técnica de copiar, diagnosticar o restaurar no acredita titularidad ni resuelve las reglas locales sobre protección tecnológica. Aquí no se afirma una excepción legal general para «preservación». La [licencia de iOpenPod](https://github.com/TheRealSavi/iOpenPod) y las licencias locales se revisan por separado de los materiales de los juegos.

## Qué se comprobó

Las pruebas sintéticas de `tests/juegos.rs` cubren disposiciones ZIP, entradas hostiles, compatibilidad, falta de espacio, instalaciones interrumpidas, no sobrescritura, respaldo/restauración, carpetas preparadas y privacidad de metadatos. `tests/autorizacion.rs` añade identidad desconocida, diagnóstico de solo lectura, registro sin datos sensibles, desinstalación cortada y respaldo dañado. Algunas comparaciones con paquetes reales son ignoradas por omisión y requieren material externo: no deben contarse como archivos de prueba públicos ni como pruebas ejecutadas en cualquier entorno.

La regresión de `device_sync` verifica que sincronizar y retirar música propia no modifica juegos, partidas ni autorización. Es una comparación automática de bytes sobre datos sintéticos, distinta de abrir un juego después de una sincronización real.

El registro físico del 28 de noviembre de 2026 corresponde a un **Classic 7G con firmware 2.0.4**: Tetris fue transferido mediante la operación de Sustain y posteriormente abrió y permitió jugar; Bejeweled recuperó una partida previa y la finalizó. También abrieron Asphalt4, Tamagotchi, SONG SUMMONER y Cake Mania 3 después de corregir autorización mediante herramienta externa y completar archivos faltantes. No se atribuye a Sustain la generación de esa autorización. El resultado no certifica todos los títulos ni otras generaciones.

La lección de ese ensayo fue concreta: un juego podía estar en el menú con su manifiesto y tener solo una fracción de sus recursos. Y un almacén de autorización podía tener una cabecera aparentemente válida sin una sesión utilizable. La inspección de archivos y la respuesta del firmware resuelven preguntas diferentes.

Referencias: `crates/ipod_games/src/{paquete,zip,biblioteca,compat,dispositivo,autorizacion,operaciones,huella}.rs` (`Origen`, `Zip::abrir`, `Biblioteca::importar`, `veredicto`, `diagnosticar`, `instalar`, `desinstalar`, `respaldar`, `restaurar`, `recuperar`); `crates/ui_gtk/src/games_dialog.rs`; `crates/ipod/src/itunesdb.rs` (`write_playlist`); `crates/device_sync/src/tests/ipod.rs` (`la_musica_no_toca_juegos_partidas_ni_autorizacion`). La investigación interna de juegos, especialmente su registro físico y receta de recuperación, respalda las afirmaciones históricas sin publicar paquetes ni datos de cuentas.
