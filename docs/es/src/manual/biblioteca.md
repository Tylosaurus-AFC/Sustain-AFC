# Biblioteca y vistas

La biblioteca es el corazón de Sustain-AFC. Toda tu información (etiquetas, estrellas, reproducciones, saltos y listas) vive en una base de datos SQLite local. Las etiquetas de los archivos solo se leen al importar y, si lo autorizas, se actualizan cuando editas un campo.

## Vistas principales

En la barra lateral izquierda encontrarás las vistas clásicas:

- **Canciones:** tabla densa a ancho completo, ordenable por cualquier columna, con selección múltiple, casillas de verificación, estrellas en línea y edición directa. Haz clic derecho en el encabezado de columnas para mostrar u ocultar campos (como *BPM*, *Reproducciones*, *Valoración del álbum* o *Última reproducción*).
- **Álbumes:** incluye un conmutador **Cuadrícula | Cover Flow** que recuerda tu elección.
  - **Cuadrícula:** muro de portadas. Haz clic en un álbum para ver sus canciones o reproducirlo.
  - **Cover Flow:** portada central grande con reflejo y hasta ocho portadas laterales inclinadas a cada lado. Funciona con arrastre táctil con inercia, rueda del ratón, flechas del teclado y barra deslizadora inferior. Debajo aparece la tabla del álbum seleccionado.
- **Artistas:** ofrece tres modos de discografía —**Artistas**, **Géneros** y **Compositores**—. A la izquierda ves la lista (o mosaicos de portadas por género) y a la derecha los álbumes completos con sus canciones.

![Vista de Álbumes con Cover Flow activo](../assets/capturas/cover-flow.png)

## Valoración de canciones y de álbumes

- **Canciones:** haz clic o toca las cinco estrellas en la tabla para asignar de 1 a 5 estrellas. Toca de nuevo la última estrella activa para quitar la valoración.
- **Álbumes:** en las cabeceras de **Álbumes**, **Artistas** y en el título central de **Cover Flow** verás cinco estrellas táctiles. Si no valoras el álbum manualmente, Sustain-AFC muestra atenuado (con medias estrellas) el promedio de sus canciones valoradas.

## Editar información y carátulas

Selecciona una o varias canciones y pulsa `Ctrl+I` (o clic derecho → **Obtener información**) para abrir el editor de metadatos. Desde ahí puedes cambiar título, artista, álbum, año, género, compositor, comentarios, letra y carátula.

- Por omisión, los cambios se guardan solo en SQLite. Para escribir también en las etiquetas de los archivos, activa la opción correspondiente en [Preferencias](preferencias.md); esta ventana no incluye un interruptor para hacerlo.
- Las estadísticas de escucha (reproducciones, saltos, fechas) **nunca** se escriben en los archivos de audio.

## Búsqueda y navegador de columnas

- Usa el cuadro de búsqueda superior para filtrar al instante por título, artista, álbum o género.
- Activa el **Navegador de columnas** para filtrar en cascada por Género → Artista → Álbum sobre la tabla de canciones.

## Duplicados y carpetas excluidas

- En **Preferencias → Avanzado → Carpetas excluidas** puedes agregar carpetas con **+** o quitarlas con **−** para que el escaneo las ignore (sin borrar canciones ya indexadas).
- La herramienta de duplicados te permite revisar pistas repetidas antes de decidir qué conservar; nunca borra archivos sin tu confirmación.
