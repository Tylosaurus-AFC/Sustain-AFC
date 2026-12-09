# Instalación, actualización y desinstalación

Sustain-AFC se distribuye oficialmente como paquete `.deb` para **Debian 13 (Trixie) en arquitectura `amd64`**. Puede funcionar en derivados cercanos con versiones compatibles de GTK4 y GStreamer, pero Debian 13 es la plataforma probada.

## Requisitos previos

- Linux con entorno de escritorio (probado en GNOME sobre Debian 13).
- Espacio en disco para su biblioteca, carátulas en caché y respaldos de iPod si va a sincronizar dispositivos.
- Si va a usar un iPod: el sistema debe montar el almacenamiento USB del iPod como carpeta normal (en GNOME ocurre automáticamente al enchufarlo).

## Instalar desde el paquete `.deb`

1. Descargue el archivo `sustain-afc_*.deb` más reciente desde la página de [Releases en GitHub](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases).
2. Abra una terminal en la carpeta donde guardó el archivo (por ejemplo, `~/Descargas`).
3. Ejecute:

```bash
sudo apt install ./sustain-afc_*.deb
```

Usar `apt install ./archivo.deb` (en lugar de `dpkg -i`) permite que `apt` descargue e instale automáticamente todas las dependencias necesarias: GTK4, GStreamer y sus plugins de audio, Avahi (para compartir biblioteca en red local) y `libsecret` / `secret-tool` (para guardar la sesión de Last.fm de forma segura).

Una vez terminado, Sustain-AFC aparecerá en el menú de aplicaciones de su escritorio. También puede abrirlo desde la terminal con:

```bash
sustain-afc
```

## Actualizar a una versión nueva

Cuando salga una nueva versión, descargue el nuevo `.deb` y ejecute exactamente el mismo comando:

```bash
sudo apt install ./sustain-afc_*.deb
```

Sus datos de biblioteca (base SQLite), preferencias (`sustain.toml`) y respaldos **no se borran** al actualizar. Si la nueva versión incluye cambios en la base de datos, las migraciones se aplican automáticamente al abrir la aplicación.

> **Consejo:** antes de actualizar a una versión grande, conviene tener una copia reciente de su carpeta de configuración y base de datos (`~/.local/share/sustain/` y `~/.config/sustain/`).

## Desinstalar

Para quitar la aplicación conservando su biblioteca y preferencias:

```bash
sudo apt remove sustain-afc
```

Si también desea eliminar los archivos del paquete en el sistema:

```bash
sudo apt purge sustain-afc
```

Ninguno de estos comandos borra sus archivos de música ni las carpetas donde usted guarda sus canciones.
