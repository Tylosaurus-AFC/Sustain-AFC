# Agregar música e importar listas de iTunes

## Agregar archivos a la biblioteca

1. Abre **Preferencias** con `Ctrl+,` y ve a **Avanzado**.
2. En **Ubicación de la biblioteca**, selecciona tu carpeta de música y pulsa **Analizar**.
3. Puedes arrastrar archivos o carpetas a la ventana. Con la organización desactivada, solo se indexan los que ya están dentro de la raíz de la biblioteca; con **Mantener organizada la carpeta de la biblioteca**, los archivos nuevos se copian a la raíz administrada.

La carpeta de entrada permite detectar archivos y **revisarlos antes de confirmar la importación**. Configúrala en **Preferencias → Avanzado**. La detección no autoriza borrar archivos de origen.

## Importar listas desde XML de iTunes

La interfaz pública **no ofrece una migración completa de la base de iTunes**. Importa listas M3U, M3U8 o XML y las vincula con canciones que ya están indexadas.

1. Conserva una copia de tu biblioteca de iTunes y de su XML.
2. Copia la música que quieras usar a Linux y analízala como se explica arriba.
3. En el menú principal, elige **Importar lista…** y selecciona el XML.
4. Revisa el resumen de listas importadas y canciones no encontradas.

Se conserva el orden de los elementos que se pueden vincular. El importador omite las carpetas de listas y crea listas normales: **no importa reglas inteligentes, estrellas, contadores ni fechas desde el XML**. Para reglas inteligentes propias de Sustain-AFC, usa su importación/exportación JSON.

Los archivos con DRM no son reproducibles. Si hay música que solo existe en tu iPod, respáldalo y rescata esos archivos antes de habilitar la escritura o sincronizar.
