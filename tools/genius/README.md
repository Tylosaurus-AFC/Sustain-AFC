# Datos de Genius

Estos ayudantes GPL-3.0-or-later preparan los datos que consume el motor Rust.
Solo requieren Python 3 y su biblioteca estándar en Linux; no necesitan paquetes de pip.
No cambian los pesos, filtros ni reglas de selección de Genius v2.1 y de la
configuración predeterminada `v2 final mejorado` con Paso A. Solo leen la biblioteca
SQLite; no escriben etiquetas, música, la base de la app ni dispositivos.

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh
# Sin ninguna consulta de red (también sirve con una caché vacía):
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
# Otra biblioteca y datos aislados:
bash tools/genius/genius_actualizar.sh --offline --database /ruta/library.sqlite \
  --data-dir /ruta/auxiliary --cache-dir /ruta/cache --config-dir /ruta/config
```

La biblioteca debe existir y tener el esquema de Sustain-AFC: `tracks` y
`track_acoustics`. No se necesita un CSV ni música para generar los datos. Se
admiten bibliotecas vacías y canciones aún sin análisis acústico. Para obtener
mejores afinidades, complete el análisis de audio desde la app.

El modo auxiliar `genius_datos.py --desde-datos JSON --bib CSV --salida JSON`
reprocesa datos ya preparados para comparación offline. Su CSV necesita las
columnas `id`, `title`, `album` y `skip_count`; no participa en la cadena normal,
que siempre obtiene estos campos directamente de SQLite.

## Inventario de la cadena

| Módulo | Llama o importa | Entrada → salida |
|---|---|---|
| `genius_actualizar.sh` | `genius_actualizar.py` | Argumentos/entorno → proceso Python |
| `genius_actualizar.py` | Los dos recolectores, `genius_datos.py`, `genius_exportar.py`, `genius_config.py` | SQLite y caché → respaldos, log, JSON y grafo local |
| `genius_lastfm.py` | `genius_config.py`, biblioteca estándar | `tracks` y API → `lastfm-similares.json`: artistas, canciones, tags de artista |
| `genius_lastfm2.py` | `genius_lastfm.py`, `genius_config.py` | `tracks` y API → misma caché: identidad completa y tags de canción |
| `genius_datos.py` | `genius_motor2.py`, `genius_motor_v1.py` | SQLite y caché → `genius-datos.json`; opcionalmente referencias Python |
| `genius_motor2.py` | `genius_motor_v1.py`, funciones Paso A de `genius_datos.py` | Identidad, tags, metadatos y acústica → puntuaciones y candidatas |
| `genius_motor_v1.py` | `genius_config.py`, biblioteca estándar | `tracks LEFT JOIN track_acoustics` y caché → metadatos y vectores normalizados |
| `genius_exportar.py` | `genius_motor2.py`, `genius_config.py` | Motor y anteriores `ids.tsv` → `genius-sustain/{Extras.itdb,ids.tsv,cuid.txt}` |
| Rust `sustain-genius::Motor::cargar` | JSON local | `genius-datos.json` → Parecidas, Iniciar Genius y Mixes |

`genius_preparar.py` migra datos históricos de iTunes; `genius_mixes_aparato.py`
simula un dispositivo. Ninguno pertenece a esta cadena ni se distribuye aquí.
Tampoco se incluyen experimentos ni evaluaciones contra bibliotecas personales.
La instalación privada conserva sus herramientas originales sin modificaciones.

## Rutas y credenciales

Por omisión la identidad es `sustain-afc` (`SUSTAIN_XDG_NAME` permite otra).
Se respetan raíces XDG absolutas; si no, se usa `$HOME`:

- Datos: `$XDG_DATA_HOME/sustain-afc` o `~/.local/share/sustain-afc`.
- Biblioteca: `library.sqlite` dentro de datos.
- Caché: `$XDG_CACHE_HOME/sustain-afc/lastfm-similares.json`.
- Configuración: `$XDG_CONFIG_HOME/sustain-afc/lastfm.json`.

Los argumentos prevalecen sobre `SUSTAIN_GENIUS_DATA_DIR`,
`SUSTAIN_GENIUS_DATABASE`, `SUSTAIN_GENIUS_CACHE_DIR` y
`SUSTAIN_GENIUS_CONFIG_DIR`. Se conserva `SUSTAIN300E_DIR` como raíz compatible
cuando no hay una raíz nueva explícita. La app pasa la biblioteca realmente
abierta, identidad, caché y ruta exacta de credenciales
(`SUSTAIN_GENIUS_CREDENTIALS_FILE`), también con `--local-scope` y `--database`.

La red es opcional. Los recolectores usan solamente `api_key` del `lastfm.json`
de la app o `LASTFM_API_KEY` del usuario. No necesitan contraseña, sesión ni
`shared_secret`, y no hacen scrobbling. Consultan por HTTPS
`https://ws.audioscrobbler.com/2.0/`: `artist.getSimilar`, `artist.getTopTags`,
`track.getSimilar`, `artist.getInfo` y `track.getTopTags`. **Envían nombres de
artistas y títulos**. No envían audio ni rutas. Si faltan credenciales o falla la
red se continúa con la caché. `--offline` o `GENIUS_SIN_RED=1` omiten ambos
recolectores: el cálculo y la reproducción posteriores son locales.

La ejecución mantiene un candado exclusivo, baja prioridad cuando la inicia la
app, un hilo numérico y pausas cooperativas (`GENIUS_PAUSA_ARCHIVO`). Guarda
respaldos fechados antes de publicar; con `GENIUS_AUTO=1` conserva los tres
respaldos automáticos más recientes. Los manuales no se eliminan. Primero
genera ambos resultados en una carpeta temporal; reemplaza cada archivo con
renombrado y conserva los marcadores `activo` y `mixes-activo`. Los archivos del
grafo se reemplazan individualmente, no como una transacción entre procesos.
El log es `<datos>/genius-actualizar.log`.

Generar el grafo **no activa la escritura del iPod**. Los marcadores y la vista
previa de sincronización siguen controlando su publicación. No active Genius
nativo sin revisar la compatibilidad del modelo y tener respaldo.

## Pruebas reproducibles, sin red

```bash
python3 -m unittest discover -s tools/genius/tests -v
cargo test -p sustain-genius --test cadena_publica --locked
```

La prueba Rust crea una biblioteca ficticia, ejecuta la cadena Python y carga
el JSON con el mismo lector que la app. Compara candidatas y listas contra
referencias calculadas en Python. No necesita datos personales ni dispositivos.
