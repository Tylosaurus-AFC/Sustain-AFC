# Reproducción, ecualizador y visualizador

Sustain-AFC reproduce música de forma nativa usando **GStreamer**. Soporta los formatos habituales sin DRM: FLAC, ALAC, AAC (`.m4a`), MP3, Ogg Vorbis, Opus, WAV y AIFF.

## Controles básicos

En la barra superior encontrará:

- Botones de **Anterior**, **Reproducir / Pausa** y **Siguiente** (dimensionados para usarse cómodamente con ratón o pantalla táctil).
- Pantalla central (*LCD*) con portada, título, artista, álbum, barra de progreso y tiempo transcurrido/restante.
- Controles de **Aleatorio** (*Shuffle*), **Repetir** (desactivado, repetir todo, repetir una) y deslizador de **Volumen**.
- **Cola de reproducción (*A continuación*):** muestra las próximas canciones y permite reordenar o quitar pistas sin alterar la lista original.

Sustain-AFC se integra con los controles multimedia del escritorio (**MPRIS**): puede pausar, cambiar de pista o ver la letra sincronizada desde la barra del sistema o el *notch* de GNOME.

## Reproducción sin pausas y fundido

- **Sin pausas (*gapless*):** los álbumes en vivo o conceptuales pasan de una pista a la siguiente sin silencios artificiales.
- **Fundido cruzado (*crossfade*):** opcional desde **Preferencias → Reproducción**, con duración ajustable.
- **Suspensión del sistema:** si cierra la tapa del portátil o suspende el equipo, la reproducción se pausa y el audio se recupera limpiamente al volver.

## Ecualizador y nivelación de volumen

- **Ecualizador de 10 bandas:** ábralo desde el menú principal (**≡ → Ecualizador**). Incluye preajustes clásicos y permite guardar ajustes propios.
- **Ajuste de volumen (Sound Check / ReplayGain):** nivela el volumen percibido entre discos grabados a distinta intensidad para que no tenga que subir y bajar el volumen entre canciones.

## Visualizador a pantalla completa

Abra el menú principal (**≡ → Visualizador**) o presione `Ctrl+T`.

![Visualizador a pantalla completa de Sustain-AFC](../assets/capturas/visualizador.png)

- Muestra 64 bandas de espectro y una onda decorativa que toma los colores de la carátula actual (o del tema del sistema si no hay portada).
- Funciona hasta 30 fps con bajo consumo de CPU. Al cerrar (`Esc` o botón **Cerrar visualizador**), el análisis espectral se desconecta por completo para no gastar recursos en segundo plano.
