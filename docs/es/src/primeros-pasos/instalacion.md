# Instalación, actualización y desinstalación

Sustain-AFC se distribuye oficialmente como paquete `.deb` para **Debian 13 (Trixie) en arquitectura `amd64`**. Puede funcionar en derivados cercanos con versiones compatibles de GTK4 y GStreamer, pero Debian 13 es la plataforma probada.

## Requisitos previos

- Linux con entorno de escritorio (probado en GNOME sobre Debian 13).
- Espacio en disco para tu biblioteca, la caché de carátulas y los respaldos de iPod si vas a sincronizar dispositivos.
- Si vas a usar un iPod: el sistema debe montar su almacenamiento USB como una carpeta normal (en GNOME ocurre automáticamente al conectarlo).

## Instalar desde el paquete `.deb`

1. Descarga el archivo `sustain-afc_*.deb` más reciente desde la página de [Releases en GitHub](https://github.com/Tylosaurus-AFC/Sustain-AFC/releases).
2. Abre una terminal en la carpeta donde guardaste el archivo (por ejemplo, `~/Descargas`).
3. Ejecuta:

```bash
sudo apt install ./sustain-afc_*.deb
```

Usa `apt install ./archivo.deb` en lugar de `dpkg -i`: así `apt` instala automáticamente GTK4, GStreamer, sus plugins de audio y las demás dependencias obligatorias.

Hay dos componentes opcionales que no se instalan por omisión:

- Para compartir biblioteca con descubrimiento mDNS: instala `avahi-daemon avahi-utils`.
- Para usar Last.fm: instala `libsecret-tools` y un llavero como `gnome-keyring`.

Al terminar, Sustain-AFC aparecerá en el menú de aplicaciones de tu escritorio. También puedes abrirlo desde la terminal con:

```bash
sustain-afc
```

## Actualizar a una versión nueva

Cuando salga una versión nueva, descarga el `.deb` y ejecuta el mismo comando:

```bash
sudo apt install ./sustain-afc_*.deb
```

Tu biblioteca (base SQLite), tus preferencias (`settings.toml`) y tus respaldos **no se borran** al actualizar. Si la versión nueva cambia la estructura de la base de datos, las migraciones se aplican solas al abrir la aplicación.

> **Consejo:** antes de una actualización grande, guarda una copia reciente de `~/.local/share/sustain-afc/` y `~/.config/sustain-afc/`.

## Desinstalar

Para quitar la aplicación y conservar tu biblioteca y preferencias:

```bash
sudo apt remove sustain-afc
```

Si también quieres eliminar los archivos de configuración del paquete en el sistema:

```bash
sudo apt purge sustain-afc
```

El paquete público guarda los datos en `~/.local/share/sustain-afc/`, las preferencias en `~/.config/sustain-afc/settings.toml` y las cachés en `~/.cache/sustain-afc/`. Si defines las variables XDG correspondientes con rutas absolutas, la carpeta base cambia.

Ninguno de estos comandos borra tus archivos de música ni las carpetas donde guardas tus canciones.
