# Glosario

- **ALAC (Apple Lossless Audio Codec):** formato de compresión de audio sin pérdida compatible con iPod Classic y otros reproductores.
- **Cover Flow:** vista visual de álbumes que muestra la carátula seleccionada al centro con reflejo y las portadas vecinas inclinadas a los lados.
- **DAAP (Digital Audio Access Protocol):** protocolo de red local para compartir bibliotecas musicales entre equipos en la misma red.
- **DRM (Digital Rights Management):** cifrado de restricción de uso (como FairPlay en archivos `.m4p`). Sustain-AFC no reproduce ni sincroniza archivos con DRM.
- **FLAC (Free Lossless Audio Codec):** formato libre de compresión de audio sin pérdida. Sustain-AFC lo reproduce nativamente y puede transcodificarlo al vuelo a AAC al sincronizar con un iPod.
- **Gapless (sin pausas):** reproducción continua entre pistas consecutivas sin silencios artificiales.
- **Genius / Genius Mixes:** motor local de Sustain-AFC que sugiere listas y mezclas continuas por afinidad acústica y de metadatos, sin servidores externos.
- **HashAB:** firma usada por nano 6G/7G para validar su catálogo. Compartir esta firma no significa que ambos modelos tengan el mismo nivel de pruebas; consulta la matriz.
- **iTunesDB / iTunesCDB / iTunesSD:** formatos de base de datos interna que usan las distintas generaciones de iPod (Classic, nano 6G, shuffle 4G).
- **MPRIS:** interfaz estándar de Linux (D-Bus) que permite al escritorio mostrar la canción actual, letras y controles multimedia.
- **ReplayGain / Sound Check:** mecanismos de nivelación del volumen percibido. Classic/nano usan campos del catálogo; el shuffle puede recibir ganancia incorporada en la copia de audio, sin modificar el original.
- **Scrobble:** registro de una canción escuchada enviado a Last.fm.
- **SQLite (modo WAL):** motor de base de datos local con archivos auxiliares `-wal` y `-shm` mientras se usa WAL donde Sustain-AFC guarda la biblioteca, listas y estadísticas.
- **VoiceOver (iPod shuffle 4G):** clips de audio generados localmente para que el iPod shuffle anuncie por voz el título, artista y nombre de lista.
