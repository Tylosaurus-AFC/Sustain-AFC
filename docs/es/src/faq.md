# Preguntas frecuentes (FAQ)

### ¿Sustain-AFC es iTunes o está hecho por Apple?
No. Sustain-AFC es un proyecto independiente de código abierto (`GPL-3.0-or-later`), sin relación con Apple Inc. Recupera el flujo clásico de biblioteca local y sincronización de iPod en Linux.

### ¿Cuál es la diferencia entre Sustain y Sustain-AFC?
Sustain (`open-sustain/sustain`) es el proyecto original creado por AnnoyingTechnology y sus colaboradores. Sustain-AFC parte de su commit `b3a41491b0eb2cf8845c718fce49b2284da2032a` (25 de noviembre de 2026) y agrega sincronización bidireccional de iPod (Classic, nano 6G, shuffle 4G), Genius y Genius Mixes locales, Cover Flow, valoración de álbumes, Last.fm integrado, VoiceOver y empaquetado para Debian 13. Consulta `ORIGIN.md` para ver el detalle completo.

### ¿Habrá versión para Windows o macOS?
No. Sustain-AFC es exclusivo para Linux (GTK4 + GStreamer, con Debian 13 `amd64` como plataforma de referencia). Windows y macOS están fuera de alcance.

### ¿Sustain-AFC modifica o borra mis archivos de música?
Por omisión, **no**. Con **Mantener organizada la carpeta de la biblioteca** apagado, que es lo predeterminado, nunca mueve, renombra ni copia archivos. Las estadísticas de escucha (reproducciones, saltos y fechas) viven solo en SQLite; las estrellas son metadatos editables que pueden guardarse en las etiquetas si habilitas esa escritura. El permiso de escritura en iPods también está desactivado por omisión.

### ¿Puedo sincronizar un iPhone, iPad o iPod touch?
No. Esos dispositivos usan protocolos completamente distintos a los de los iPods clásicos (USB Mass Storage).

### ¿Incluye juegos para iPod o firmware de Apple?
No. Sustain-AFC nunca distribuye firmware, llaves criptográficas ni juegos comerciales de iPod.

### ¿Necesito conexión a internet o una cuenta para usarlo?
No. Funciona 100 % sin conexión. Los servicios en línea (Last.fm, MusicBrainz, AcoustID, LRClib) son opcionales y permanecen desactivados hasta que los configures.
