# Listas y listas inteligentes

Las listas aparecen en la barra lateral izquierda debajo de la biblioteca y pueden agruparse en **carpetas de listas** para mantener el orden.

## Listas manuales

1. Haz clic derecho en el fondo de la barra lateral y elige **Nueva lista de reproducción**.
2. Escribe un nombre y arrastra canciones o álbumes completos desde cualquier vista hacia la lista.
3. Dentro de la lista puedes reordenar canciones arrastrándolas o quitar entradas con la tecla `Supr` (quitar una canción de una lista **no** la borra de la biblioteca ni del disco).

## Listas inteligentes

Una lista inteligente es una regla viva que se actualiza sola conforme escuchas música, pones estrellas o agregas discos nuevos.

![Editor de listas inteligentes con reglas anidadas](../assets/capturas/editor-lista-inteligente.png)

### Crear una lista inteligente

1. Haz clic derecho en el fondo de la barra lateral y elige **Nueva lista inteligente…**.
2. Elige si deben cumplirse **Todas** las reglas (Y) o **Cualquiera** de ellas (O).
3. Agrega condiciones por campo: artista, álbum, género, año, valoración, reproducciones, saltos, tipo de medio (música, video musical, podcast, audiolibro), última reproducción, fecha de agregado, entre otros.
4. **Grupos anidados:** puedes añadir subgrupos de reglas dentro de una misma lista (por ejemplo: *Tipo de medio es Música* **Y** (*Valoración es al menos 4 estrellas* **O** *Reproducciones es mayor que 20*)).
5. **Límite opcional:** limita el resultado por número de canciones, minutos o megabytes, eligiendo el criterio de selección (por ejemplo, *menos reproducidas*, *más recientes*, *al azar*).
6. Activa **Actualización en vivo** si quieres que la lista cambie automáticamente al instante.

### Importar y exportar listas inteligentes en JSON

Sustain-AFC permite exportar la definición de una lista inteligente a un archivo JSON legible y volver a importarla en otra instalación. Es útil para respaldar reglas complejas o compartir recetas de listas sin compartir archivos de audio.
