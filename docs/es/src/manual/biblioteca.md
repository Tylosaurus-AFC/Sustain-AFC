# Biblioteca y vistas

La biblioteca es el corazón de Sustain-AFC. Toda la información (etiquetas, estrellas, reproducciones, saltos, listas) vive en una base de datos SQLite local; las etiquetas dentro de sus archivos solo se leen al importar y, si usted lo permite, se actualizan como cortesía cuando edita un campo.

## Vistas principales

En la barra lateral izquierda encontrará las vistas clásicas:

- **Canciones:** tabla densa a ancho completo, ordenable por cualquier columna, con selección múltiple, casillas de verificación, estrellas en línea y edición directa. Haga clic derecho en el encabezado de columnas para mostrar u ocultar campos (como *BPM*, *Reproducciones*, *Valoración del álbum* o *Última reproducción*).
- **Álbumes:** incluye un conmutador **Cuadrícula | Cover Flow** que recuerda su elección.
  - **Cuadrícula:** muro de portadas; haga clic en un álbum para expandir sus canciones o reproducirlo.
  - **Cover Flow:** portada central grande con reflejo y hasta ocho portadas laterales inclinadas a cada lado. Funciona con arrastre táctil con inercia, rueda del ratón, flechas del teclado y barra deslizadora inferior. Debajo aparece la tabla normal del álbum seleccionado.
- **Artistas:** ofrece tres modos de discografía —**Artistas**, **Géneros** y **Compositores**—. A la izquierda muestra la lista (o mosaicos de portadas por género) y a la derecha los álbumes completos con sus canciones.

![Vista de Álbumes con Cover Flow activo](../assets/capturas/cover-flow.png)

## Valoración de canciones y de álbumes

- **Canciones:** haga clic o toque las cinco estrellas en la tabla para asignar una valoración de 1 a 5 estrellas (toque de nuevo la última estrella activa para quitarla).
- **Álbumes:** en las cabeceras de **Álbumes**, **Artistas** y en el título central de **Cover Flow** verá cinco estrellas táctiles. Si no asigna una valoración propia al álbum, Sustain-AFC muestra atenuado (con medias estrellas) el promedio de las canciones valoradas de ese disco.

## Editar información y carátulas

Seleccione una o varias canciones y pulse `Ctrl+I` (o clic derecho → **Obtener información**) para abrir el editor de metadatos. Puede modificar título, artista, álbum, año, género, compositor, comentarios, letra y carátula.

- Si tiene activo el modo *No tocar mis archivos*, puede decidir en Preferencias si los cambios se quedan solo en SQLite o se reflejan en las etiquetas del archivo.
- Las estadísticas de escucha (reproducciones, saltos, fechas) **nunca** se escriben dentro de los archivos de audio.

## Búsqueda y navegador de columnas

- Use el cuadro de búsqueda superior para filtrar al instante por título, artista, álbum o género.
- Active el **Navegador de columnas** para filtrar en cascada por Género → Artista → Álbum sobre la tabla de canciones.

## Duplicados y carpetas excluidas

- En **Preferencias → Biblioteca → Carpetas excluidas** puede añadir carpetas con **+** o quitarlas con **−** para que el escaneo las ignore (sin borrar canciones ya indexadas).
- La herramienta de duplicados le permite revisar pistas repetidas antes de decidir qué conservar; nunca borra archivos automáticamente sin su confirmación.
