# Reproducción, ecualizador y visualizador

Sustain-AFC reproduce música de forma nativa usando **GStreamer**. Soporta los formatos habituales sin DRM: FLAC, ALAC, AAC (`.m4a`), MP3, Ogg Vorbis, Opus, WAV y AIFF.

## Controles básicos

En la barra superior encontrarás:

- Botones de **Anterior**, **Reproducir / Pausa** y **Siguiente** (dimensionados para usarse cómodamente con ratón o pantalla táctil).
- Pantalla central (*LCD*) con portada, título, artista, álbum, barra de progreso y tiempo transcurrido/restante.
- Controles de **Aleatorio** (*Shuffle*), **Repetir** (desactivado, repetir todo, repetir una) y deslizador de **Volumen**.
- **Cola de reproducción (*A continuación*):** muestra las próximas canciones y permite reordenar o quitar pistas sin alterar la lista original.

Sustain-AFC se integra con los controles multimedia del escritorio (**MPRIS**): puedes pausar, cambiar de pista o ver la letra sincronizada desde clientes MPRIS compatibles; la visualización de letras depende del cliente.

## Reproducción sin pausas y fundido

- **Sin pausas (*gapless*):** los álbumes en vivo o conceptuales pasan de una pista a la siguiente sin silencios artificiales.
- **Fundido cruzado (*crossfade*):** opcional desde **Preferencias → Reproducción**, con duración ajustable.
- **Suspensión del sistema:** si cierras la tapa del portátil o suspendes el equipo, la reproducción se pausa y el audio se recupera limpiamente al volver.

## Ecualizador y nivelación de volumen

- **Ecualizador de 10 bandas:** ábrelo desde el menú principal (**≡ → Ecualizador**). Incluye preajustes clásicos y permite guardar ajustes propios.
- **Ajuste de volumen (Sound Check / ReplayGain):** nivela el volumen percibido entre discos grabados a distinta intensidad para que no tengas que subir y bajar el volumen entre canciones.

## Visualizador a pantalla completa

Abre el menú principal (**≡ → Visualizador**) o presiona `Ctrl+T`.

![Visualizador a pantalla completa de Sustain-AFC](../assets/capturas/visualizador.png)

- Muestra 64 bandas de espectro y una onda decorativa que toma los colores de la carátula actual (o del tema del sistema si no hay portada).
- La frecuencia está limitada a 25 fps; el consumo depende del equipo. Al cerrar (`Esc` o botón **Cerrar visualizador**), el análisis espectral se desconecta por completo para detener el análisis del visualizador.
