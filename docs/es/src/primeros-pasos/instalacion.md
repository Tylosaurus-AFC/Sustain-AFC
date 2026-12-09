# Instalación, actualización y desinstalación

Sustain-AFC se distribuye oficialmente como paquete `.deb` para **Debian 13 (Trixie) en arquitectura `amd64`**. Puede funcionar en derivados cercanos con versiones compatibles de GTK4 y GStreamer, pero Debian 13 es la plataforma probada.

## Requisitos previos

- Linux con entorno de escritorio (probado en GNOME sobre Debian 13).
- Espacio en disco para tu biblioteca, carátulas en caché y respaldos de iPod si vas a sincronizar dispositivos.
- Si vas a usar un iPod: el sistema debe montar el almacenamiento USB del iPod como carpeta normal (en GNOME ocurre automáticamente al enchufarlo).

## Instalar desde el paquete `.deb`

1. Descarga el archivo `sustain-afc_*.deb` más reciente desde la página de [Releases en GitHub](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases).
2. Abre una terminal en la carpeta donde guardaste el archivo (por ejemplo, `~/Descargas`).
3. Ejecuta:

```bash
sudo apt install ./sustain-afc_*.deb
```

Usar `apt install ./archivo.deb` (en lugar de `dpkg -i`) permite que `apt` descargue e instale automáticamente todas las dependencias necesarias: GTK4, GStreamer y sus plugins de audio, bibliotecas de reproducción. Para compartir mediante descubrimiento mDNS, instala `avahi-daemon avahi-utils`; para Last.fm, `libsecret-tools` y un llavero como `gnome-keyring`. Son componentes opcionales, no dependencias obligatorias del paquete público.

Una vez terminado, Sustain-AFC aparecerá en el menú de aplicaciones de tu escritorio. También puedes abrirlo desde la terminal con:

```bash
sustain-afc
```

## Actualizar a una versión nueva

Cuando salga una nueva versión, descarga el nuevo `.deb` y ejecuta exactamente el mismo comando:

```bash
sudo apt install ./sustain-afc_*.deb
```

Tus datos de biblioteca (base SQLite), preferencias (`settings.toml`) y respaldos **no se borran** al actualizar. Si la nueva versión incluye cambios en la base de datos, las migraciones se aplican automáticamente al abrir la aplicación.

> **Consejo:** antes de actualizar a una versión grande, conviene tener una copia reciente de tu carpeta de configuración y base de datos (`~/.local/share/sustain-afc/` y `~/.config/sustain-afc/`).

## Desinstalar

Para quitar la aplicación conservando tu biblioteca y preferencias:

```bash
sudo apt remove sustain-afc
```

Si también deseas eliminar los archivos del paquete en el sistema:

```bash
sudo apt purge sustain-afc
```

El paquete público usa `~/.local/share/sustain-afc/` para datos, `~/.config/sustain-afc/settings.toml` para preferencias y `~/.cache/sustain-afc/` para cachés. Las variables XDG correspondientes cambian la carpeta base si contienen rutas absolutas.

Ninguno de estos comandos borra tus archivos de música ni las carpetas donde guardas tus canciones.
