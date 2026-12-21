# Solución de problemas

## La aplicación no abre o faltan bibliotecas al instalar el `.deb`

- Si instalaste el paquete con `dpkg -i` en lugar de `apt`, es posible que falten dependencias. Ejecuta:
  ```bash
  sudo apt --fix-broken install
  ```
- Asegúrate de usar **Debian 13 (Trixie) `amd64`** o una distribución con versiones compatibles de GTK4 (`>= 4.18`) y GStreamer.

## Mis canciones aparecen como «faltantes» (signo de exclamación)

- Si tu música está en un disco externo o una unidad de red, verifica que esté montada antes de abrir Sustain-AFC.
- Si moviste tu carpeta de música a otra ruta, actualiza la **Ubicación de la biblioteca** en **Preferencias → Avanzado** y vuelve a escanear.
- Si usas enlaces simbólicos, verifica que el destino exista, sea legible y tenga un formato admitido.

## El iPod no aparece en la barra lateral

- Verifica que el cable USB transfiera datos (algunos cables solo cargan).
- Revisa en tu gestor de archivos si Linux montó el volumen del iPod y si tienes permisos de lectura y escritura sobre esa carpeta.
- Consulta la [Matriz de compatibilidad](compatibilidad.md): los dispositivos iOS (iPhone, iPad, iPod touch) no aparecen porque no son compatibles.

## No se pueden reproducir archivos `.m4p` o canciones de Apple Music

Los archivos `.m4p` (FairPlay DRM) y las pistas de suscripción de Apple Music están cifrados con DRM. Sustain-AFC no incluye ni incluirá herramientas para eludir DRM.

## Last.fm no guarda la sesión

Verifica que tengas instalado y activo el servicio de llavero de tu escritorio (`gnome-keyring` y `secret-tool`). En Debian 13, instala `libsecret-tools` para obtener `secret-tool` (es un paquete sugerido, no una dependencia obligatoria).

## Compartir biblioteca (DAAP) no aparece en otros equipos

- Verifica que el servicio `avahi-daemon` esté activo (`systemctl status avahi-daemon`).
- Revisa que tu cortafuegos local permita el tráfico mDNS (UDP 5353) y el puerto TCP 3689 dentro de tu red local.

## Paneles transparentes fuera de GNOME

Algunos paneles (como Preferencias) usan colores con nombre del tema de GNOME/libadwaita, como `@window_bg_color`. En Debian 13 con GNOME se ven bien, pero en otros escritorios o temas GTK4 que no definan esos colores el fondo puede verse transparente. **No lo hemos probado fuera de GNOME.** Como solución provisional, agrega en `~/.config/gtk-4.0/gtk.css` la línea `@define-color window_bg_color #f6f5f4;` (o un color oscuro si usas tema oscuro) y reinicia Sustain-AFC.
