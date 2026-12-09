# VoiceOver: ponerle voz a una biblioteca sin pantalla

El shuffle no tiene una pantalla donde consultar el título o elegir una lista. VoiceOver resuelve esa ausencia con pequeños archivos de voz asociados al catálogo. La aplicación genera las frases en la computadora; el iPod reproduce el WAV correspondiente. No envía los nombres de canciones a un servicio de síntesis en Internet.

La implementación que sigue pertenece al motor shuffle 3G/4G. Hay pruebas de sincronización en un **4G**; eso no confirma el comportamiento del 3G ni convierte el soporte de VoiceOver de un nano en una función implementada por esta ruta.

## Un identificador, una frase y un archivo

`write_shuffle_catalogue`, en `crates/device_sync/src/ipod_library.rs`, recorre las pistas y las listas. Para una pista construye `título. artista` cuando el artista existe; sin artista usa solo el título. El texto vacío no se sintetiza. Los nombres de las listas se leen como tales.

```text
iPod_Control/
  Speakable/
    Tracks/<identificador>.wav
    Playlists/<identificador>.wav
    Messages/                  avisos existentes
    System/                    avisos existentes
  iTunes/iTunesSD
```

`voiceover_file_name` deriva el nombre del identificador persistente (`dbid` para pistas e `id` para listas), no de su posición en la tabla ni del nombre del artista. Así «Faro de sal», de «Orquesta Bruma», puede renombrarse conservando la asociación con la misma pista; el contenido de voz se actualiza. No es una exportación de los modelos de síntesis al dispositivo.

Primero se escriben los WAV, después se limpian los archivos de eventos que el firmware interpreta por posición y al final se publica `iTunesSD`. La bandera de VoiceOver se activa solamente si hay al menos una pista y **todas las pistas** recibieron voz. Los fallos de síntesis en listas se intentan, pero no forman parte de ese recuento: la bandera por sí sola no garantiza voz en cada lista. Esta diferencia es verificable en el código y conviene comprobarla en el aparato.

`write_voiceover_if_changed` compara tamaño **y bytes**. Una normalización puede cambiar las muestras sin cambiar la longitud del WAV; comparar solo tamaños dejaba voces antiguas. La corrección `15387e0` agregó esa comparación y una regresión que también protege `Messages` y `System`. La sincronización normal no regenera esos avisos del sistema; los ensayos históricos que los tradujeron fueron una operación aparte.

## Del texto al sintetizador

La preferencia se guarda por dispositivo: habilitación e idioma. Los mapas `device_voiceover_enabled` y `device_voiceover_language` se trasladan a `PreparedSyncRequest` y de allí a `speak_with_language`. Desactivar la opción evita sintetizar pistas y publica la base con la bandera apagada; no implica borrar avisos protegidos.

```mermaid
flowchart TD
    A[Título y artista o nombre de lista] --> B[Idioma por dispositivo]
    B --> C{WAV vigente en caché}
    C -->|Sí| H[Comparar bytes y escribir si cambió]
    C -->|No| D[Piper local]
    D -->|Falla o no existe| E[pico2wave]
    E -->|Falla o no existe| F[espeak-ng]
    D --> G[Normalizar y medir WAV]
    E --> G
    F --> G
    G --> H
    H --> I[Publicar iTunesSD al completar las pistas]
```

Piper necesita su ejecutable en `venv/bin/piper` dentro del directorio configurado y un modelo `.onnx`. Para `es_MX` intenta primero la voz configurada; para otros idiomas busca el primer archivo con prefijo de idioma. Si hay varios modelos del mismo idioma, el orden de lectura del directorio no constituye una selección de voz reproducible. Conviene mantener una sola candidata por idioma.

Si Piper falla, se intenta `pico2wave`, y después `espeak-ng`, a 150 palabras por minuto. La detección preliminar del motor se incorpora a la clave, pero al escribir se usa el **motor que realmente produjo el audio**. Así un fallo temporal de Piper no guarda una voz de reserva bajo una identidad falsa de Piper.

| Idioma solicitado | Reserva pico2wave | Reserva espeak-ng |
|---|---|---|
| Español de México o valor desconocido | `es-ES` | `es-419` |
| Español de España | `es-ES` | `es` |
| Inglés de EE. UU./Reino Unido | `en-US` / `en-GB` | `en-us` / `en-gb` |
| Francés, alemán, italiano | `fr-FR`, `de-DE`, `it-IT` | `fr`, `de`, `it` |
| Portugués de Brasil | **`es-ES`** | `pt-br` |
| Japonés | **`en-US`** | `ja` |

Las reservas en negritas son limitaciones reales: la elección de idioma no garantiza una voz nativa si faltan modelos. El dialecto de Piper también depende del modelo instalado. Conviene escuchar una frase de prueba antes de generar cientos de archivos.

## Nivel, velocidad y caché

`normalize_voiceover_wav` genera PCM de 16 bits mono. No fija una nueva frecuencia mediante `-ar`; conserva la que aporta la síntesis. Mide LUFS y pico verdadero, aplica ganancia lineal y verifica otra vez. Objetivo: −16 LUFS; techo antes de normalizar: −1.5 dBTP; techo final: −1 dBTP; ganancia máxima ±20 dB. La fórmula es el mínimo entre la ganancia hacia el objetivo y la permitida por el pico, ambas acotadas. Hay tres intentos y cada exceso reduce la ganancia por ese exceso más 0.4 dB. Si no se obtiene una salida segura no se publica el WAV bajo la receta normalizada.

Las frases menores a 400 ms se rellenan con silencio **solo durante la medición** para que R128 tenga una ventana suficiente. Ese relleno no alarga el archivo entregado. La normalización no cambia timbre ni velocidad; la velocidad de Piper se configura antes mediante `--length-scale`, inicialmente `0.85`. Valores menores lo aceleran.

La clave SHA-256 abreviada incluye texto, idioma, nombre de voz, velocidad, motor y constantes de normalización `norm-v2`. Los WAV se publican mediante temporal y renombrado. La caché evita resintetizar frases idénticas, pero no incluye el contenido/hash del `.onnx` ni la versión completa del ejecutable: sustituir un modelo conservando exactamente su nombre puede reutilizar audio anterior. Cambiar el nombre de voz o renovar únicamente la caché generada resuelve esa situación sin tocar música.

Ejemplo ficticio: seleccionar español de México y sintetizar «Camino de espuma. Cuarteto del Alba». Con Piper disponible se usa el modelo mexicano; si falta, pico2wave pronuncia español de España. Ambas salidas pueden superar la prueba técnica de nivel, pero solo una escucha informa si la pronunciación corresponde a lo esperado. Después se verifica que el WAV de la pista y el de la lista «Viaje corto» están relacionados con sus identificadores correctos.

## Motores y modelos tienen licencias diferentes

No se incluye ninguna voz de Apple. Tampoco debe extraerse una voz comercial de otra instalación para redistribuirla con el proyecto. El hecho de ejecutar localmente un sintetizador no concede derechos sobre sus modelos.

| Componente | Licencia/procedencia comprobada | Consecuencia para una distribución |
|---|---|---|
| Piper histórico de Rhasspy | MIT en su archivo de licencia | Conservar aviso y licencia si se redistribuye esa versión; revisar dependencias |
| Piper de OHF, `piper1-gpl` | GPL-3.0 según su repositorio | No describir todos los binarios llamados Piper como MIT; fijar versión y avisos correspondientes |
| eSpeak NG | GPL-3.0-or-later según su README oficial | Revisar también datos y cualquier voz adicional; el código llama su síntesis normal, no presupone licencia de voces MBROLA |
| pico2wave/SVOX Pico | Código Apache-2.0; Debian trata los datos `pico/lang` por separado y los clasifica como `other`, sin fuentes completas | El paquete está en `non-free`, aunque Debian lo considera redistribuible; revisar y conservar el `copyright` de la versión concreta, sin llamar Apache a todos sus datos |
| Modelo `es_MX-claude-high` | Su `MODEL_CARD` declara `apache-2.0` para el conjunto de datos y remite al proyecto de entrenamiento | Es una declaración de procedencia, no una auditoría independiente de derechos de voz ni de todos los archivos del modelo |

Fuentes primarias consultadas para estas distinciones: [licencia del Piper histórico](https://github.com/rhasspy/piper/blob/master/LICENSE.md), [Piper OHF](https://github.com/OHF-Voice/piper1-gpl), [licencia de eSpeak NG](https://github.com/espeak-ng/espeak-ng#license-information), [copyright de SVOX en Debian](https://metadata.ftp-master.debian.org/changelogs/non-free/s/svox/svox_1.0+git20130326-13_copyright) y [tarjeta del modelo mexicano](https://huggingface.co/rhasspy/piper-voices/blob/main/es/es_MX/claude/high/MODEL_CARD). La [documentación oficial de voces](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/VOICES.md) exige revisar la licencia individual de cada modelo. Las consultas públicas no incluyeron textos ni archivos de bibliotecas reales.

Para sustituir una voz, el usuario obtiene de su proveedor una versión con permisos adecuados y conserva `MODEL_CARD`, licencia y avisos. Instala el `.onnx` y su `.onnx.json` compatible en un directorio local; configura `SUSTAIN300E_PIPER`, `SUSTAIN300E_PIPER_VOZ` y, si hace falta, `SUSTAIN300E_PIPER_VELOCIDAD`. Los nombres son parámetros existentes. La variable de voz se aplica directamente al caso mexicano; otros idiomas dependen de la búsqueda por prefijo. Antes de empaquetar modelos para terceros se debe resolver explícitamente cualquier ambigüedad documental. Una alternativa operativa es instalar eSpeak NG desde la distribución y no distribuir modelos neuronales.

## Evidencia y comprobación pendiente

El registro del 2 de diciembre de 2026 documenta mensajes españoles generados con Piper y verificados por transcripción en el shuffle 4G. Transcribir el WAV comprueba su contenido verbal; no comprueba el botón VoiceOver, el orden de listas ni la escucha con audífonos. Además, esos mensajes de sistema no son la misma operación que el recorrido ordinario `Tracks/Playlists`.

El cierre del 4 de diciembre registra pruebas automáticas de nivel, señales demasiado bajas limitadas a +20 dB, rechazo tras agotar reintentos y sustitución de WAV de igual tamaño. Las regresiones viven en `crates/device_sync/src/voiceover.rs` y `ipod_library.rs`. No agregamos una prueba física nueva al escribir este capítulo.

Queda por comprobar en un shuffle 4G: nombre correcto por canción, selector y nombres de listas, avisos del sistema, volumen relativo con música y persistencia tras expulsar/reconectar. El shuffle 3G necesita su propia sesión. Una bandera activada en `iTunesSD`, una transcripción correcta y una prueba sintética son tres evidencias distintas; ninguna sustituye ese recorrido con los botones.

Referencias: `crates/device_sync/src/voiceover.rs` (`speak_with_language`, `active_synthesizer`, `piper_model_for_language`, `normalize_voiceover_wav`, `measure_wav_loudness_peak`); `crates/device_sync/src/ipod_library.rs` (`write_voiceover_if_changed`, `write_shuffle_catalogue`); `crates/ipod/src/shuffle.rs` (`voiceover_file_name`, `write_itunes_sd`); `crates/app_runtime/src/device_sync.rs` (traslado de preferencias). Evidencia histórica privada: `OTROS-IPODS.md`, `AUDIO-IPOD.md`, `PLAN.md` y resultados de las tarjetas nano/shuffle, sin exportar información personal.
