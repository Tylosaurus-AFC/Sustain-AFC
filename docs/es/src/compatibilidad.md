# Compatibilidad: una función, un modelo y una evidencia

Esta matriz describe **Sustain-AFC**, con el código integrado en `master` hasta `ebbc307`, revisado el **8 de diciembre de 2026**. No es una lista de capacidades teóricas del hardware ni una certificación de todos los firmwares. Una generación reconocida por USB puede seguir sin prueba de reproducción, y una base escrita correctamente puede seguir sin mostrarse en pantalla.

Los registros históricos llaman inicialmente «6.5G» al Classic de ensayo, pero el diagnóstico posterior identificó el **modelo MC297, firmware 2.0.4: Classic 7G**. Las pruebas sintéticas con modelo B562 corresponden a `Classic2`/6.5G y **no prueban que se haya ensayado físicamente otro aparato**. Esta corrección evita extender el resultado a tres generaciones.

## Cómo leer los estados

| Código | Estado | Qué permite afirmar |
|---|---|---|
| **PF** | Probado físicamente | Existe registro de esa operación en ese aparato. Se especifica si fue lectura de archivos, generación/guardado o confirmación del usuario. No garantiza toda la experiencia. |
| **VP** | Validación parcial | Hay pruebas automáticas, simulación, validación de estructura o sincronización real; falta una parte sustancial del flujo en firmware, escucha o repetición. |
| **EX** | Experimental | Hay implementación o ruta de preparación con limitaciones particulares y falta validación suficiente de extremo a extremo. |
| **NP** | No probado | No se encontró evidencia particular de esa función en esa generación. No se deduce un resultado de otra generación. |
| **NC** | No compatible | El camino funcional no está implementado o admitido por Sustain-AFC, o el formato no ofrece esa función. No equivale siempre a incapacidad del hardware. |

Los sufijos remiten a [evidencia](#evidencia-y-condiciones). **P** es la referencia de las celdas NP de modelos reconocidos; **U**, la de los no admitidos. No se enumeran variantes de capacidad o color como si fueran generaciones nuevas. «Inteligentes» distingue reglas nativas de una lista evaluada y congelada; «recuperación» significa reintento de sincronización, no restauración de firmware.

## Catálogo y estadísticas

| Modelo / generación | Música | Listas | Inteligentes | Carátulas | Valoraciones | Reproducciones | Saltos |
|---|---|---|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 2G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 3G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod 4G monocromo | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| iPod photo / color | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| mini 1G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| mini 2G | NP·P | NP·P | NP·P | NC·P | NP·P | NP·P | NP·P |
| video 5G | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V |
| video 5.5G | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V | NP·V |
| Classic 6G (2007) | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| Classic 6.5G (2008) | VP·R | VP·R | VP·R | VP·R | VP·R | VP·R | VP·R |
| **Classic 7G (2009)** | VP·C | VP·C | VP·C | VP·C | VP·C | **PF·C** | **PF·C** |
| nano 1G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 2G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 3G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 4G | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P | NP·P |
| nano 5G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| **nano 6G** | VP·N | VP·N | VP·N | VP·N | VP·N | **PF·N** | VP·N |
| nano 7G | NP·P | NP·P | NP·P | VP·N7 | NP·P | NP·P | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |
| shuffle 3G | NP·P | NP·P | NP·S | NC·S | NC·S | NP·P | NP·P |
| **shuffle 4G** | VP·S | VP·S | VP·S | NC·S | NC·S | **PF·S** | **PF·S** |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U | NC·U |

Las celdas PF de contadores indican que se **leyeron e importaron datos procedentes del aparato**. Falta completar la prueba humana «escuchar/saltar, sincronizar dos veces y comprobar exactamente una importación» para todos los escenarios. Las valoraciones VP se refieren a serialización y lectura del catálogo, sin dar por cerrada una ronda física de edición en ambos sentidos.

En shuffle, las listas inteligentes son **listas materializadas por Sustain**, sin motor de reglas inteligentes en el firmware. El estado `NP·S` del 3G en esa columna indica que, aunque el escritor compartido está probado, la música y el uso real del 3G siguen sin ensayo físico. Las carátulas VP·N7 tienen pruebas de formatos y enlaces, pero no certifican reproducción en el nano 7G.

## Genius, voz y nivel

| Modelo / generación | Genius nativo desde canción | Genius Mixes nativos | VoiceOver generado | Sound Check / nivel |
|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NC·O | NP·P |
| iPod 2G | NP·P | NP·P | NC·O | NP·P |
| iPod 3G | NP·P | NP·P | NC·O | NP·P |
| iPod 4G monocromo | NP·P | NP·P | NC·O | NP·P |
| iPod photo / color | NP·P | NP·P | NC·O | NP·P |
| mini 1G | NP·P | NP·P | NC·O | NP·P |
| mini 2G | NP·P | NP·P | NC·O | NP·P |
| video 5G | NP·V | NP·V | NC·O | NP·V |
| video 5.5G | NP·V | NP·V | NC·O | NP·V |
| Classic 6G | NP·P | NP·P | NC·O | NP·P |
| Classic 6.5G | VP·R | VP·R | NC·O | VP·R |
| **Classic 7G** | **PF·G** | VP·G | NC·O | VP·A |
| nano 1G | NP·P | NP·P | NC·O | NP·P |
| nano 2G | NP·P | NP·P | NC·O | NP·P |
| nano 3G | NP·P | NP·P | NC·O | NP·P |
| nano 4G | NP·P | NP·P | NC·O | NP·P |
| nano 5G | NC·U | NC·U | NC·O | NC·U |
| **nano 6G** | VP·G | VP·G | NC·O | VP·A |
| nano 7G | NP·P | NP·P | NC·O | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U |
| shuffle 3G | NC·S | NC·S | VP·O | VP·A |
| **shuffle 4G** | NC·S | NC·S | VP·O | VP·A |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U |

NP en Genius de un modelo antiguo **no afirma que su firmware lo tenga**. El serializador general puede transportar campos sin validación de menú o función para ese aparato; solo las generaciones con evidencia G o R tienen un resultado positivo acotado. En shuffle, una lista Genius guardada en Sustain puede copiarse como lista normal, pero eso no cambia las celdas NC de Genius nativo.

Sound Check/nivel combina dos mecanismos distintos: campo nativo en Classic/nano y ganancia incorporada en la copia del shuffle. No se afirma equivalencia con el cálculo de iTunes. La nueva receta de audio y las sustituciones de VoiceOver posteriores a las mediciones históricas siguen pendientes de escucha física.

## Otros medios, juegos y recuperación

| Modelo / generación | Podcasts | Audiolibros | Videos | Fotos | Juegos IPG | Manual | Recuperación al reintentar |
|---|---|---|---|---|---|---|---|
| iPod 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 3G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod 4G monocromo | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| iPod photo / color | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| mini 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| mini 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| video 5G | NP·V | NP·V | EX·V | NC·M | EX·J | NP·V | NP·V |
| video 5.5G | NP·V | NP·V | EX·V | NC·M | EX·J | NP·V | NP·V |
| Classic 6G | NP·P | NP·P | EX·M | VP·M | EX·J | NP·P | NP·P |
| Classic 6.5G | VP·M | VP·M | EX·M | VP·M | EX·J | VP·R | VP·R |
| **Classic 7G** | VP·M | VP·M | VP·M | VP·M | **PF·J** | VP·C | VP·R |
| nano 1G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| nano 2G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| nano 3G | NP·P | NP·P | EX·M | NC·M | EX·J | NP·P | NP·P |
| nano 4G | NP·P | NP·P | EX·M | NC·M | EX·J | NP·P | NP·P |
| nano 5G | NC·U | NC·U | NC·U | NC·U | EX·J | NC·U | NP·U |
| **nano 6G** | VP·M | VP·M | NC·M | NC·M | NC·J | VP·N | VP·R |
| nano 7G | NP·P | NP·P | NC·M | NC·M | NC·J | NP·P | NP·P |
| shuffle 1G | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |
| shuffle 2G | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |
| shuffle 3G | VP·M | VP·M | NC·S | NC·S | NC·J | NP·P | NP·P |
| **shuffle 4G** | VP·M | VP·M | NC·S | NC·S | NC·J | VP·S | VP·R |
| touch / iPhone | NC·U | NC·U | NC·U | NC·U | NC·J | NC·U | NP·U |

Las fotos en NC fuera de Classic describen la aplicación actual: no significa que un iPod photo o un nano carezcan de pantalla o de soporte fotográfico en otros programas. El nano 7G admite video en su hardware, pero el perfil actual de Sustain no lo declara `plays_video`; por eso aparece como NC. El reconocimiento de compatibilidad de un paquete IPG para nano 5G tampoco habilita el motor musical de ese modelo.

«Manual» significa seleccionar o agregar pistas y listas manteniendo lo ya administrado según el modo; el arrastre táctil en hardware no queda certificado. «Recuperación» exige archivos y base recuperables mediante el journal y un nuevo intento. No implica reparación de sistemas de archivos FAT, discos averiados, firmware, batería ni restauración de fábrica. No existe un actualizador ni restaurador de firmware para ninguno de estos modelos.

## Evidencia y condiciones

### P — Perfiles implementados, validación por función pendiente

`crates/ipod/src/profile.rs::Family`, `MODEL_NUMBERS`, `profile`, `uses_itunes_sd`, `uses_sqlite`, `is_classic` y `supports_info_sync` distinguen las generaciones. Hay perfiles para 1G–4G, photo, mini 1/2, video 5/5.5, Classic 6/6.5/7, nano 1/2/3/4/6/7 y shuffle 3/4. `validated` permanece en `false` en todos: no es una tabla viva de los ensayos posteriores. El comentario inicial del archivo también es anterior al soporte nuevo de nano/shuffle; se usaron las variantes y condiciones del código, no ese comentario histórico.

NP indica que ni esa tabla ni una prueba compartida bastan para aprobar la función en cada generación. Las primeras familias, mini y shuffle carecen de formatos de carátulas en sus perfiles. Las pruebas de tamaños y rangos del serializador no verifican lectura del firmware de las otras familias.

### U — Dispositivos fuera del motor admitido

No hay `Family::Nano5`, `Shuffle1` ni `Shuffle2`, ni transporte de biblioteca para touch/iPhone. Las pruebas `unsupported_and_unknown_models_have_no_family` cubren modelos no admitidos. Una futura recuperación podría requerir diagnóstico externo; aquí NP no ofrece un procedimiento de restauración probado. [Interior del iPod](libro/08-interior-ipod.md).

### V — iPod Video 5G/5.5G: sin acceso físico al almacenamiento

`crates/ipod/src/profile.rs` contempla perfiles para video 5G y 5.5G, y el motor de video los habilita junto con Classic y nano 3G/4G. Sin embargo, el intento de solo lectura registrado el **28 de noviembre de 2026** sobre un aparato identificado tentativamente como 5G/5.5G no obtuvo enumeración por USB, tabla de particiones ni acceso al disco, y tampoco entró en modo disco. Por ello no existe evidencia física de sincronización, reproducción ni recuperación en estas generaciones: las funciones generales permanecen en NP y el video en EX. [Medios por separado](libro/12-medios.md).

### C — Classic 7G real; catálogo y estadísticas

El registro del **2 de diciembre de 2026** documenta sincronización real del Classic 7G, 16 reproducciones y 10 saltos importados, base con Genius y lista reciente corregida sin podcasts, además de la comparación de juegos y autorización contra respaldo. El historial registra nuevas sincronizaciones posteriores. PF en estadísticas significa adquisición real de los datos; VP en música, listas, carátulas y valoración refleja que el protocolo completo de firmware y escucha sigue abierto. No se convirtió automáticamente el ✅ agregado del checklist en PF de cada función.

Fuentes de contraste: últimas secciones de `docs/PLAN.md`, checklist por función, historial `2262aed` y pruebas de `crates/device_sync/src/tests/ipod.rs`. El modelo físico se corrigió en el diagnóstico de juegos del 28 de noviembre. [Sincronización](libro/09-sincronizacion.md).

### N y N7 — Nano, dos generaciones distintas

**N:** nano 6G sincronizado el 2 de diciembre con 371 pistas y 28 reproducciones importadas, sin faltantes ni temporales en la comprobación registrada. La lectura desde `Dynamic.itdb` es evidencia física de los contadores. La reproducción tras reemplazar copias AAC, listas y podcasts todavía requería ensayo en el aparato. Las carátulas tienen pruebas de serialización, enlaces y actualización sin recopiar audio; falta certificar su visualización.

**N7:** `d2654bf` y las pruebas de `crates/ipod/src/artwork/tests.rs`/`nano.rs` validan formatos y enlaces coherentes de carátulas para nano 6G **y** 7G. Son evidencia estructural; no se usó un nano 7G físico. La firma HashAB, iTunesCDB y las bases SQLite se comparten por código sin extender por ello los resultados reales del 6G. [Formatos](libro/08-interior-ipod.md).

### S — Shuffle 4G real y representación compartida con 3G

La primera implementación registra un shuffle 4G con 25 pistas y 25 archivos de voz; el 2 de diciembre se sincronizaron 99 pistas y se importaron dos reproducciones y tres saltos desde `iTunesStats`. Eso acredita escritura y lectura de archivos reales, sin cerrar la escucha del audio y VoiceOver de las recetas actuales. Los cambios `b91cce9`, `15387e0` y el motor de audio posterior corrigen reintentos sin Stats iniciales, sustitución de voces y preparación del nivel.

El escritor `crates/ipod/src/shuffle.rs` sirve para 3G y 4G; sus pruebas de `iTunesSD` y listas materializadas no se convierten en reproducción física del 3G. No hay interfaz de estrellas, carátulas ni ejecución nativa de Genius en esos formatos. [Volumen](libro/10-volumen.md), [voz](libro/11-voiceover.md).

### G — Genius: distinguir canción, mezcla y revisión de poda

**Classic 7G:** el registro del **3 de diciembre** contiene cuatro listas de 25 guardadas por el aparato y comparación de coincidencias `24/25`, `24/25`, `23/25`, `23/25` con la variante «v2 final». PF se limita a la generación y guardado por canción observados; no prueba todas las semillas ni todos los controles.

**Nano 6G:** hay listas guardadas anteriores a la corrección de afinidad parcial, con poca coincidencia contra la biblioteca completa. El arreglo integrado `1049a32` exige afinidad, 15–25 candidatas y más del 10 % ausente para modo parcial. Su resultado en firmware aún requiere repetición; por eso se mantiene VP para el comportamiento actual.

**Mezclas:** se escribieron y releyeron contenedores y miembros en Classic y nano. Faltan pruebas de pantalla, mosaicos, reproducción sostenida y confirmar si el firmware permanece dentro de los miembros o expande el grafo. `PRUEBA-GENIUS-CLASSIC.md` describe el ensayo, no un resultado completado. [Genius](libro/06-genius.md), [mezclas](libro/07-genius-mixes.md).

### A y O — Audio y VoiceOver

**A:** la cifra histórica −19.1 → −16.0 LUFS se registró para el shuffle en la jornada del 2 de diciembre. No consta una captura analógica calibrada con salida, carga y ajustes completos, ni prueba equivalencia de volumen con iTunes. Después se descartó tratar `rths.volume` como ganancia acústica arbitraria y se integró el motor de copias `m3`. Las pruebas sintéticas verifican códec, ganancia/pico, conservación del original y sustituciones. Falta escucha física de la receta vigente. Classic conserva su ruta ordinaria (`2262aed`); no se mide de nuevo cada original ni toda copia ALAC universalmente.

**O:** el generador produce WAV para Tracks/Playlists del shuffle, con pruebas de preparación, forma de onda y sustituciones. Las transcripciones históricas de mensajes en español validan texto audible en archivos, sin probar el botón ni el menú de VoiceOver del firmware. La generación normal no regenera todos los mensajes de sistema. Nano puede tener una función de voz en su firmware, pero no se ha integrado aquí el escritor equivalente: NC describe ese alcance. [Volumen](libro/10-volumen.md), [VoiceOver y licencias](libro/11-voiceover.md).

### M — Medios preparados y serializados

Podcasts y audiolibros tienen pruebas de clasificación, marcadores, banderas y envío a Classic/nano/shuffle. El protocolo físico por modelo sigue abierto. Shuffle recibe voz/audio y flags, no capítulos gráficos ni velocidad local del reproductor. Para video del Classic, el 2 de diciembre se recodificaron siete archivos y se midieron picos entre −8.6 y −2.9 dBTP: eso verifica los archivos, pero queda pendiente escucharlos y reproducirlos en pantalla.

La ruta fotográfica está condicionada por `Family::is_classic` en `device_sync/src/ipod_library.rs`; las pruebas del escritor no prueban otro modelo. Los perfiles de video habilitados son video 5/5.5, Classic y nano 3/4; en las generaciones sin ensayo se conserva EX, sin prometer una receta compatible con cada límite histórico. [Medios por separado](libro/12-medios.md).

### J — Juegos y partidas

El registro del **28 de noviembre** confirma por el usuario que seis juegos abrían en el Classic 7G después de reponer la autorización existente mediante una herramienta externa; al menos uno conservó su partida. PF se limita a esos juegos y condiciones. La instalación completa desde Sustain, todos los títulos y el caso que todavía pedía reinstalación no se declaran resueltos.

`crates/ipod_games/src/compat.rs` diferencia plataformas de paquetes: video 5/5.5, Classic/nano 3 y nano 4/5. Las celdas EX significan reconocimiento y preparación, sin ensayo físico propio de esas generaciones. No se distribuyen paquetes ni llaves, y no se genera `IC-Info.sidb`. La sincronización musical tiene pruebas de regresión que protegen juegos, partidas y autorización. [Juegos](libro/13-juegos.md).

### R — Simulación y recuperación, no desconexión USB real

`crates/device_sync/src/tests/ipod_disconnections.rs` inyecta fallos sobre carpetas para Classic **B562**, nano **6G** y shuffle **4G** en copia de audio, catálogos, carátulas y Genius. También prueba limpieza de temporales propios. El escritor Classic compartido permite hablar de validación parcial de su mecanismo en 7G, pero no de una desconexión real superada. Los ensayos físicos con USB y los reinicios del firmware siguen pendientes por modelo.

La publicación es atómica **por archivo**, no para todas las bases a la vez. La propiedad de catálogo ajeno del shuffle tiene una limitación específica: `ensure_library_is_ours` consulta iTunesDB y no establece la misma barrera sobre una iTunesSD ajena cuando aquella no existe. El encabezado «respaldando» tampoco crea un respaldo completo: eso es un requisito externo previo. [Sincronización](libro/09-sincronizacion.md), [respaldos y recuperación](libro/15-respaldos.md).

## Mantener la matriz

Una prueba nueva debe identificar modelo/generación, firmware cuando afecte, versión del programa, preparación, operación realizada, resultado y límites. Para cambiar VP a PF no basta agregar otra prueba de bytes. Para cambiar NP a compatible no basta con que otro nano o shuffle haya funcionado. Los registros privados se usan como trazabilidad editorial; sus bibliotecas, rutas, números de serie y autorizaciones no forman parte del libro público.
