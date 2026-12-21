# Volumen: convertir un archivo no es igualar su sonoridad

Un iPod puede aceptar dos canciones y reproducir una mucho más fuerte que la otra. El formato responde a «¿puede decodificarla?»; la sonoridad, a «¿con qué nivel percibido llega?». El problema del shuffle obligó a separar esas preguntas. También mostró que un número escrito en una base binaria puede parecer razonable y producir un resultado equivocado en el firmware.

Este capítulo describe el código integrado hasta el cierre del motor de audio del 4 de diciembre de 2026. Las recetas anteriores explican las decisiones, pero no son parámetros vigentes. Las mediciones históricas no equivalen a una comparación controlada con iTunes.

## Cinco cantidades que no conviene confundir

| Cantidad | Qué expresa | Qué no permite concluir |
|---|---|---|
| Códec/contenedor | MP3, AAC-LC, ALAC; M4A es un contenedor | Un `.m4a` puede contener AAC o ALAC |
| Bitrate, kb/s | Datos por segundo; condiciona espacio y compresión | 256 kb/s no significa mayor volumen que 128 kb/s |
| Frecuencia y profundidad | Muestras por segundo y resolución PCM | Subirlas no recupera información perdida |
| LUFS integrado | Sonoridad ponderada del material medido | No describe por sí solo sus picos ni su dinámica |
| Pico verdadero, dBTP | Estimación del máximo al reconstruir la señal | Tener muestras bajo 0 dBFS no garantiza ausencia de picos entre muestras |

El *clipping* aparece cuando la señal excede el rango representable. Un codificador con pérdida puede crear picos superiores a los del PCM de entrada. Por eso el motor mide el AAC **después** de decodificarlo. La normalización lineal multiplica todas las muestras por el mismo factor y conserva las proporciones dinámicas. Un limitador cambia las crestas de la señal; aquí está desactivado inicialmente y es una opción experimental.

El análisis de biblioteca y la verificación de copias son rutas distintas. `crates/analysis/src/lib.rs`, `Analyzer`, obtiene BPM, tonalidad, acústica y formas de onda; el DSP incluido localmente (*vendorizado*) tiene su propia procedencia en `crates/dsp/PROVENANCE.md`. Los documentos de análisis distinguen código incorporado de propuestas y limitaciones de conformidad BS.1770. El motor de iPod mide las copias mediante FFmpeg `ebur128=peak=true`; no convierte una estimación previa del analizador en certificado de la salida final. El análisis previo puede aportar el LUFS utilizado al preparar el shuffle.

## Qué copia y qué convierte

`ConversionPlan` en `crates/app_runtime/src/ipod_transcode.rs` decide entre copia, audio, compacto y video. Sin modo compacto, los archivos MP3/M4A/M4B/WAV/AIFF compatibles, hasta 48 kHz y 16 bits según los metadatos disponibles, siguen la ruta de copia. Las etiquetas de volumen heredadas, por sí solas, **no** obligan a recodificar Classic/nano: esa excepción fue corregida en `cf7960c`. El cierre `2262aed` conserva la ruta ordinaria del Classic; el nuevo motor de normalización actúa donde se recomprime.

Las fuentes sin pérdida incompatibles se convierten a ALAC de 16 bits. Para frecuencias superiores al límite se conserva la familia: 88.2/176.4 kHz pasan a 44.1; 96/192 kHz a 48. Si falta la frecuencia, se eligen 44.1 kHz. Ogg/Opus y otras fuentes con pérdida que requieren conversión pasan a AAC. Recodificar MP3 a AAC no restaura la calidad perdida; el modo compacto es una decisión de espacio y compatibilidad, no una mejora del original.

En modo compacto se conserva una fuente MP3/AAC si cumple frecuencia y bitrate —hasta la tasa seleccionada más 8 kb/s—; el motor comprueba además las condiciones necesarias para reutilizarla. El shuffle tiene una condición adicional de sonoridad y pico. Si debe recodificarse, su AAC-LC queda a 44.1 kHz, uno o dos canales y 128/192/256 kb/s según la selección. El valor de reserva es 256 kb/s.

Los originales no se modifican. La caché identifica ruta, tamaño, fecha y receta; en AAC incorpora codificador, versión y parámetros. `CacheSession` fija las copias durante la operación y la poda evita expulsarlas mientras todavía se necesitan. El límite inicial de caché es 20 GB. Esto responde a un fallo real: una copia preparada con letras desaparecía antes de llegar a la fase de copia.

```mermaid
flowchart TD
    A[Original] --> B[Plan por modelo y opciones]
    B --> C[Copia compatible]
    B --> D[Conversión en caché privada]
    D --> E[Decodificar y medir copia final]
    E --> F{Pasa verificación}
    F -->|Sí| G[Publicar copia preparada]
    F -->|No| H[Reintentar por picos o informar error]
    C --> I[Classic y nano: Sound Check separado]
    G --> I
    G --> J[Shuffle: nivel incorporado al audio]
```

## La ganancia exacta del shuffle

En `compute_linear_gain`, con LUFS finito `L`, pico verdadero `P`, objetivo `T` y techo previo `C`:

```text
deseada = clamp(T − L, −20, +20)
permitida_por_pico = clamp(C − P, −20, +20)
aplicada = min(deseada, permitida_por_pico)
peak_limited = aplicada < deseada − 0.05
factor_de_amplitud = 10^(aplicada/20)
```

La receta `m3` usa `T = −16 LUFS`, `C = −2 dBTP` y exige pico final `≤ −1 dBTP`. Si faltan LUFS finitos o el pico no es finito, no amplifica. El silencio puro se trata como ausencia de sonoridad, no como una orden de ganancia infinita.

Ejemplo ficticio: «Luz de puerto» mide −23 LUFS y −3 dBTP. Querría +7 dB, pero solo admite +1 dB antes de codificar. Queda aproximadamente en −22 LUFS, sin comprimir su dinámica. «Kilómetro azul», a −9 LUFS y −0.2 dBTP, necesita −7 dB: esa atenuación también respeta el techo. Es razonable que la primera siga más baja. El informe debe explicarlo mediante `peak_limited`, no esconderlo detrás de una promesa de volumen idéntico.

Hay hasta cuatro intentos AAC. Cuando el pico decodificado supera el techo, se reduce la ganancia por el exceso más 0.4 dB. Un error de formato o decodificación no se arregla reintentando a ciegas. `verify_converted_copy` comprueba códec, perfil LC cuando se informa, frecuencia hasta 48 kHz, canales 1–2, duración y decodificación/medición completa. La tolerancia de duración es `max(2 s, 5 % del origen)`. Esta rutina devuelve la sonoridad obtenida; **no exige** que toda pista alcance exactamente −16 LUFS.

El shuffle puede conservar un MP3/AAC que ya esté dentro de ±1 LU del objetivo, con pico `≤ −1 dBTP`, sin etiquetas de ganancia conflictivas y compatible con la tasa y formato elegidos. En el resto de casos la corrección va dentro del audio. El campo `sound_check` se pone en cero en la pista preparada del shuffle para evitar repetir la corrección.

## Sound Check y volumen manual

Classic y nano usan un campo Sound Check separado del ajuste manual. Aquí el llamador importa tanto como la función: `measured_sound_check` puede medir una copia final de cualquier códec decodificable, pero `prepare_sync_request` **no la llama para todas las pistas**. El cierre `2262aed` conserva el comportamiento ordinario del Classic y reduce el alcance que describía la nota inicial del motor.

En el código vigente se considera recodificada una pista cuyo destino cambió y que usa compacto, o que tiene análisis vigente y un plan que atenúa el audio. En ese caso se mide la copia final. Para una pista con pérdida copiada tal cual se usa el LUFS del análisis de biblioteca, si existe; añadir letras no constituye recodificación de audio. ALAC y otras copias sin pérdida no reciben automáticamente una nueva medición universal. Sin análisis o sin una ruta aplicable puede conservarse el valor existente o quedar sin corrección, según los datos preparados. La promesa de normalizar todas las pistas sin análisis sería falsa.

Si la medición falla, por ejemplo ante material protegido, el código registra la limitación y recurre al análisis de biblioteca o a cero. `68d6565` evita abortar toda la sincronización por ese caso. Cuando sí se recodifica, medir la copia evita sumar su atenuación al cálculo correspondiente al original.

La fórmula de `sound_check` es:

```text
g = clamp(−16 − LUFS, −20, +20)
soundcheck = round(1000 × 10^(−g/10))
```

Se acota a `1..u32::MAX`; el valor cero expresa ausencia de corrección. Para −10 LUFS, `g = −6 dB` y el entero resulta aproximadamente 3981. Para −20 LUFS, `g = +4 dB` y resulta 398. Estos enteros no son decibeles ni porcentajes.

En `crates/ipod/src/shuffle.rs`, `volume` queda reservado al ajuste manual. La escritura actual convierte el porcentaje `p` a `20 log10(1+p/100)`, redondeado a dB enteros con signo y acotado a −48..+18; −100 % tiene el valor especial −144. Esta representación binaria no demuestra por sí sola la respuesta acústica del firmware. La normalización ya no depende de su supuesta equivalencia con una escala porcentual.

En la computadora, Sound Check es una preferencia inicialmente desactivada. Usa el análisis disponible, se combina con el volumen por canción y el general, y limita los picos antes de la salida. No es el mismo mecanismo que incorporar ganancia al AAC del shuffle. Tampoco las etiquetas `iTunNORM` son intercambiables con el campo binario de la base.

## Codificadores, etiquetas e informe

`AacEncoder` separa `FdkAacEncoder` y `FfmpegAacEncoder`. La selección `auto` prefiere el ejecutable externo `fdkaac` si está disponible y conserva FFmpeg como alternativa. El primero genera PCM intermedio y AAC-LC, y a 128 kb/s usa CBR con ancho de banda de 19 kHz. El segundo utiliza `aac_low`, `twoloop`, PNS e Intensity Stereo desactivados. La receta depende de la versión efectiva del ejecutable; `fdkaac` de Debian se identifica desde su ayuda porque `--version` no funciona en la versión ensayada.

La conversión elimina `iTunNORM`, `REPLAYGAIN_*`, `R128_*` y el `iTunSMPB` heredado. Conserva los demás metadatos y las carátulas cuando la ruta lo permite. Un nuevo `iTunSMPB` producido por fdkaac sí se conserva: describe la copia nueva y evita reutilizar relleno/gapless del archivo anterior.

| Configuración técnica actual | Efecto |
|---|---|
| `SUSTAIN300E_AAC_ENCODER=auto/fdkaac/ffmpeg` | Selección de codificador |
| `SUSTAIN300E_TARGET_LUFS` | Objetivo aceptado de −30 a −6; inicial −16 |
| `SUSTAIN300E_AUDIO_LIMITER=1` | Limitador experimental, inicialmente apagado |
| `SUSTAIN300E_AUDIO_REPORT` | Destino del informe JSON |
| `SUSTAIN300E_CACHE_IPOD` / `SUSTAIN300E_CACHE_IPOD_GB` | Ubicación y cuota de caché |

Son nombres internos existentes, no rutas personales. El informe se publica atómicamente e incluye mediciones de entrada/salida, codificador, intentos, ganancia, limitación por picos y error. Puede contener rutas de la biblioteca: se revisa y anonimiza antes de compartirlo. Una pista cuya conversión falla se informa y se excluye; no se sustituye silenciosamente por un original incompatible.

`fdkaac` es opcional y no se enlaza `libfdk-aac` dentro de Sustain-AFC. Su instalación y redistribución requieren revisar sus licencias y las de esa biblioteca; ejecutar una herramienta externa no vuelve su código parte de la licencia del proyecto. La revisión del paquete del 4 de diciembre constató la recomendación de instalación y la ausencia del ejecutable y de `libfdk` en el paquete.

## El diagnóstico y lo que realmente se midió

La primera corrección eliminó la doble atenuación: una conversión había bajado el audio y el cálculo utilizaba el LUFS del original. El registro del 2 de diciembre informa un nivel efectivo de −19.1 a −16.0 LUFS en material del shuffle 4G. El registro no describe una captura analógica calibrada, el volumen de audífonos ni la cadena completa de medición; esos números no deben citarse como sonoridad de su salida física. La escucha seguía pendiente en la lista de verificación.

Después hubo canciones con niveles desiguales. La rama `gemini/shuffle-volumen`, cuyo cambio `ed94d61` es un análisis documental y no está fusionado en `master`, enumeró hipótesis: escala de `rths.volume`, falta de análisis, corrección de picos, ajustes manuales y etiquetas. Ninguna hipótesis se vuelve resultado experimental por estar bien escrita. La rama `codex/shuffle-ganancia`, integrada (`c5194d6`), pasó la ganancia al audio. El motor posterior `m3` añadió codificador modular y verificación. El límite histórico −0.3 dBTP del ensayo del 3 de diciembre fue sustituido por −1 dBTP en **audio AAC**; la receta independiente de video todavía exige `< −0.3 dBTP`.

El 2 de diciembre se midieron siete copias de video escritas en un Classic 7G: picos entre −8.6 y −2.9 dBTP. Son mediciones de archivos convertidos, sin escucha confirmada del aparato. No prueban que cualquier video sea seguro ni equivalencia perceptual con la conversión de iTunes.

El cierre del 4 de diciembre documenta pruebas sintéticas en Debian 13, con FFmpeg y fdkaac 1.0.6, runtime/device-sync/VoiceOver sin fallos y compilación de 2174 pruebas sin GTK más 537 GTK, con `clippy` limpio. Son resultados históricos de esa revisión. Este capítulo no añade una sesión de escucha ni una medición física nueva.

## Para verificar una biblioteca distinta

Una comprobación útil usa un tono y dos pistas propias o libres: una muy comprimida y otra dinámica. Primero anota formato, tasa, LUFS y pico; prepara y mide las copias; revisa el informe y los porcentajes manuales. Luego escucha el shuffle con el mismo volumen físico, sin cambiar ecualización ni audífonos. El objetivo es comprobar la corrección y los límites por picos, no fabricar una igualdad a oído. Toda escritura requiere respaldo y el procedimiento de [sincronización](09-sincronizacion.md).

Referencias de implementación: `crates/app_runtime/src/ipod_audio_engine.rs` (`AudioEngineConfig`, `compute_linear_gain`, `verify_converted_copy`, `AudioConversionReport`); `crates/app_runtime/src/ipod_transcode.rs` (`decide_conversion`, `convert_for_shuffle_with_options`, `sound_check`, `CacheSession`, `transcode_video_with_cancel`); `crates/app_runtime/src/device_sync.rs` (`prepare_sync_request`); `crates/ipod/src/shuffle.rs` (`write_itunes_sd`). Fuentes históricas privadas revisadas: `AUDIO-IPOD.md`, `analysis-dsp-ingest.md`, `analysis-dsp-roadmap.md`, `PLAN.md`, `CHECKLIST-ITUNES.md` y el análisis de la rama de volumen. Sus rutas y bibliotecas reales se omiten deliberadamente.
