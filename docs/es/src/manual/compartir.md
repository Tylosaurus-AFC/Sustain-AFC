# Compartir biblioteca y Google Cast

Sustain-AFC funciona por completo sin conexión, pero incluye dos funciones opcionales para escuchar tu biblioteca en otros equipos de tu red local.

## Compartir biblioteca en red local (DAAP)

Puedes compartir tu biblioteca con otros clientes compatibles con **DAAP** dentro de tu red doméstica, con descubrimiento automático mediante **Avahi** / mDNS.

1. Abre **Preferencias → Compartir**.
2. Activa **Compartir mi biblioteca en la red local**.
3. Elige si compartes toda la biblioteca o solo ciertas listas, y si quieres protegerla con contraseña.
4. Pulsa **Aplicar ajustes de compartir**.

Para el descubrimiento en red instala `avahi-daemon` y `avahi-utils` (son paquetes sugeridos, no dependencias obligatorias).

El publicador de Avahi sigue el ciclo de vida de Sustain-AFC: al cerrar la aplicación, el anuncio desaparece automáticamente de la red.

## Salida a Google Cast / Android TV

Sustain-AFC puede enviar audio directamente a receptores **Google Cast** o **Android TV** en tu red local:

1. Pulsa el botón **Salida de audio (Google Cast)** en la barra superior.
2. Elige el receptor detectado en tu red (también puedes fijar uno por omisión).
3. Sustain-AFC inicia un servidor local temporal solo para entregar la pista al receptor elegido. Desde la ventana principal puedes controlar pausa, salto y volumen.

> **Nota de evidencia:** el soporte de Google Cast está implementado y cubierto por pruebas automatizadas, pero en hardware físico puede variar según el receptor y la configuración de tu cortafuegos local.
