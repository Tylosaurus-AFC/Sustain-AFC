# Biblioteca y vistas

La biblioteca es el corazón de Sustain-AFC. Toda la información (etiquetas, estrellas, reproducciones, saltos, listas) vive en una base de datos SQLite local; las etiquetas dentro de tus archivos solo se leen al importar y, si lo permites, se actualizan como cortesía cuando editas un campo.

## Vistas principales

En la barra lateral izquierda encontrarás las vistas clásicas:

- **Canciones:** tabla densa a ancho completo, ordenable por cualquier columna, con selección múltiple, casillas de verificación, estrellas en línea y edición directa. Haz clic derecho en el encabezado de columnas para mostrar u ocultar campos (como *BPM*, *Reproducciones*, *Valoración del álbum* o *Última reproducción*).
- **Álbumes:** incluye un conmutador **Cuadrícula | Cover Flow** que recuerda tu elección.
  - **Cuadrícula:** muro de portadas; haz clic en un álbum para expandir sus canciones o reproducirlo.
  - **Cover Flow:** portada central grande con reflejo y hasta ocho portadas laterales inclinadas a cada lado. Funciona con arrastre táctil con inercia, rueda del ratón, flechas del teclado y barra deslizadora inferior. Debajo aparece la tabla normal del álbum seleccionado.
- **Artistas:** ofrece tres modos de discografía —**Artistas**, **Géneros** y **Compositores**—. A la izquierda muestra la lista (o mosaicos de portadas por género) y a la derecha los álbumes completos con sus canciones.

![Vista de Álbumes con Cover Flow activo](../assets/capturas/cover-flow.png)

## Valoración de canciones y de álbumes

- **Canciones:** haz clic o toca las cinco estrellas en la tabla para asignar una valoración de 1 a 5 estrellas (toca de nuevo la última estrella activa para quitarla).
- **Álbumes:** en las cabeceras de **Álbumes**, **Artistas** y en el título central de **Cover Flow** verás cinco estrellas táctiles. Si no asignas una valoración propia al álbum, Sustain-AFC muestra atenuado (con medias estrellas) el promedio de las canciones valoradas de ese disco.

## Editar información y carátulas

Selecciona una o varias canciones y pulsa `Ctrl+I` (o clic derecho → **Obtener información**) para abrir el editor de metadatos. Puedes modificar título, artista, álbum, año, género, compositor, comentarios, letra y carátula.

- Las ediciones quedan en SQLite por omisión. La escritura de etiquetas requiere habilitar explícitamente la opción persistente descrita en [Preferencias](preferencias.md); no hay un interruptor para ello en esta ventana.
- Las estadísticas de escucha (reproducciones, saltos, fechas) **nunca** se escriben dentro de los archivos de audio.

## Búsqueda y navegador de columnas

- Usa el cuadro de búsqueda superior para filtrar al instante por título, artista, álbum o género.
- Activa el **Navegador de columnas** para filtrar en cascada por Género → Artista → Álbum sobre la tabla de canciones.

## Duplicados y carpetas excluidas

- En **Preferencias → Avanzado → Carpetas excluidas** puedes añadir carpetas con **+** o quitarlas con **−** para que el escaneo las ignore (sin borrar canciones ya indexadas).
- La herramienta de duplicados te permite revisar pistas repetidas antes de decidir qué conservar; nunca borra archivos automáticamente sin tu confirmación.
