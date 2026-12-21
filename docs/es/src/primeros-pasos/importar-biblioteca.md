# Agregar música e importar listas de iTunes

## Agregar archivos a la biblioteca

1. Abre **Preferencias** con `Ctrl+,` y ve a **Avanzado**.
2. En **Ubicación de la biblioteca**, elige tu carpeta de música y pulsa **Analizar**.
3. También puedes arrastrar archivos o carpetas a la ventana. Con la organización desactivada, solo se indexan los archivos que ya están dentro de la raíz de la biblioteca. Con **Mantener organizada la carpeta de la biblioteca**, los archivos nuevos se copian a la raíz administrada.

La carpeta de entrada detecta archivos nuevos para que puedas **revisarlos antes de confirmar la importación**. Configúrala en **Preferencias → Avanzado**. La detección no borra los archivos de origen.

## Importar listas desde XML de iTunes

La interfaz pública **no ofrece una migración completa de la base de iTunes**. Solo importa listas M3U, M3U8 o XML y las vincula con canciones que ya estén indexadas.

1. Conserva una copia de tu biblioteca de iTunes y de su archivo XML.
2. Copia a Linux la música que quieras usar y analízala como se explica arriba.
3. En el menú principal, elige **Importar lista…** y selecciona el XML.
4. Revisa el resumen de listas importadas y canciones no encontradas.

Se conserva el orden de las canciones que se logran vincular. El importador omite las carpetas de listas y crea listas normales: **no importa reglas inteligentes, estrellas, contadores ni fechas desde el XML**. Para las listas inteligentes propias de Sustain-AFC, usa la importación y exportación en JSON.

Los archivos con DRM no se pueden reproducir. Si tienes música que solo existe en tu iPod, respáldalo y rescata esos archivos antes de habilitar la escritura o sincronizar.
