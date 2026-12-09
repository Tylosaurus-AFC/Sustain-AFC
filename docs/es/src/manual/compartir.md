# Compartir biblioteca y Google Cast

Sustain-AFC funciona completamente sin conexión, pero ofrece dos funciones opcionales para disfrutar tu biblioteca en otros equipos de tu red local.

## Compartir biblioteca en red local (DAAP)

Puedes compartir tu biblioteca con otros clientes compatibles con **DAAP** dentro de tu red doméstica (descubrimiento automático mediante **Avahi** / mDNS).

1. Abre **Preferencias → Compartir**.
2. Activa **Compartir mi biblioteca en la red local**.
3. Elige si compartes toda la biblioteca o listas seleccionadas y si quieres protegerla con contraseña. Pulsa **Aplicar ajustes de compartir**.

Para el descubrimiento instala `avahi-daemon` y `avahi-utils`; son sugerencias del paquete, no dependencias obligatorias.

El publicador de Avahi está vinculado al ciclo de vida de Sustain-AFC: cuando cierras la aplicación, el anuncio desaparece automáticamente de la red.

## Salida a Google Cast / Android TV

Sustain-AFC puede enviar audio directamente a receptores **Google Cast** o **Android TV** en tu red local:

1. Pulsa el botón de **Salida de audio (Google Cast)** en la barra superior.
2. Elige el receptor detectado en tu red (también puedes fijar un receptor por omisión).
3. Sustain-AFC levanta un servidor local temporal solo para entregar la pista al receptor seleccionado y permite controlar pausa, salto y volumen desde la ventana principal.

> **Nota de evidencia:** el soporte de Google Cast está implementado y probado en pruebas automatizadas, pero en hardware físico puede variar según el receptor y la configuración del cortafuegos local.
