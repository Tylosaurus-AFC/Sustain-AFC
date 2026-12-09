# Solución de problemas

## La aplicación no abre o faltan bibliotecas al instalar el `.deb`

- Si instaló el paquete con `dpkg -i` en lugar de `apt`, es posible que falten dependencias. Ejecute:
  ```bash
  sudo apt --fix-broken install
  ```
- Asegúrese de estar en **Debian 13 (Trixie) `amd64`** o una distribución con versiones compatibles de GTK4 (`>= 4.18`) y GStreamer.

## Mis canciones aparecen como «faltantes» (signo de exclamación)

- Si su música está en un disco externo o unidad de red, verifique que el disco esté montado antes de abrir Sustain-AFC.
- Si movió su carpeta de música a otra ruta, actualice la **Carpeta de la biblioteca** en **Preferencias → Biblioteca** y ejecute un escaneo.
- Recuerde que los enlaces simbólicos solo se siguen si el enlace tiene la misma extensión que el archivo destino (por ejemplo, `cancion.mp3` → `original.mp3`).

## El iPod no aparece en la barra lateral

- Verifique que el cable USB transfiera datos (algunos cables solo cargan).
- Compruebe en su gestor de archivos si Linux montó el volumen del iPod y si usted tiene permisos de lectura/escritura sobre esa carpeta.
- Revise la [Matriz de compatibilidad](compatibilidad.md): los dispositivos iOS (iPhone, iPad, iPod touch) no aparecen porque no están soportados.

## No se pueden reproducir archivos `.m4p` o canciones de Apple Music

Los archivos `.m4p` (FairPlay DRM) y las pistas de suscripción de Apple Music están cifrados con DRM. Sustain-AFC no incluye ni incluirá herramientas para eludir DRM.

## Last.fm no guarda la sesión

Verifique que tenga instalado y activo el servicio de llavero de su escritorio (`gnome-keyring` y `secret-tool`). En Debian 13 el paquete `.deb` de Sustain-AFC declara `libsecret` / `secret-tool` como dependencia.

## Compartir biblioteca (DAAP) no aparece en otros equipos

- Compruebe que el servicio `avahi-daemon` esté activo (`systemctl status avahi-daemon`).
- Revise que su cortafuegos local permita tráfico mDNS (UDP 5353) y el puerto TCP de compartir dentro de su red local.

## Paneles transparentes fuera de GNOME

Algunos paneles (por ejemplo, Preferencias) usan colores con nombre del tema de GNOME/libadwaita, como `@window_bg_color`. En Debian 13 con GNOME se ven bien. En otros escritorios o temas GTK4 que no definan esos colores, el fondo del panel puede verse transparente. **No lo hemos probado fuera de GNOME.** Solución provisional: agregar en `~/.config/gtk-4.0/gtk.css` la línea `@define-color window_bg_color #f6f5f4;` (o un color oscuro si usas tema oscuro) y reiniciar Sustain-AFC.
