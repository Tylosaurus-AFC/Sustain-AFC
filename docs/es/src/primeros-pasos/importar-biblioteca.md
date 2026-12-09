# Importar biblioteca o migrar desde iTunes

Hay dos formas habituales de llenar Sustain-AFC: empezar con carpetas de música normales o traer una biblioteca existente de iTunes con sus listas, estrellas y contadores de reproducción.

## Opción A: Agregar carpetas o archivos sueltos

- **Escaneo de carpeta:** configure su carpeta principal en **Preferencias → Biblioteca** y pulse **Escanear biblioteca**.
- **Arrastrar y soltar:** arrastre archivos o carpetas desde su gestor de archivos directamente sobre la vista **Canciones**.
  - En modo *No tocar mis archivos*, solo se indexan archivos que ya vivan dentro de la carpeta de la biblioteca (o enlazados simbólicamente desde ella).
  - En modo *Mantener mi biblioteca organizada*, los archivos arrastrados se copian al directorio administrado, omitiendo copias idénticas byte por byte.
- **Carpeta de entrada:** si configura una carpeta vigilada para canciones nuevas, Sustain-AFC detecta archivos entrantes y los incorpora sin que usted tenga que reescanear toda la colección.

Si algún archivo no se puede importar (por estar dañado o tener un formato no soportado), la importación no se detiene: al final verá un resumen en la barra de estado con un botón **Detalles…** para revisar cada archivo omitido y el motivo.

## Opción B: Migrar desde iTunes (`iTunes Music Library.xml`)

Si usted viene de iTunes y quiere conservar años de historial —estrellas, número de reproducciones, saltos, fechas de agregado, listas manuales y listas inteligentes—, siga estos pasos:

1. **En iTunes** (antes de apagarlo para siempre): asegúrese de tener activada la opción *Compartir XML de la biblioteca de iTunes con otras aplicaciones* para que genere un archivo `iTunes Music Library.xml` actualizado.
2. **Copie su música y el archivo XML** a su equipo Linux (o a su disco de red accesible desde Linux).
3. **Configure primero la carpeta de la biblioteca** en **Preferencias → Biblioteca** de Sustain-AFC para que apunte a la carpeta donde quedaron sus archivos de audio.
4. **Importe el XML:** desde el menú principal (**≡**), elija **Importar biblioteca de iTunes…** y seleccione su `iTunes Music Library.xml`.

![Diálogo de importación de biblioteca de iTunes](../assets/capturas/importar-itunes.png)

### Qué se conserva y qué no

| Elemento | ¿Se importa? | Notas |
|---|---|---|
| Canciones locales (MP3, AAC/M4A, ALAC, WAV, AIFF) | Sí | Se enlazan con sus archivos en disco. |
| Estrellas, reproducciones, saltos y fechas | Sí | Se guardan en SQLite sin reescribir las etiquetas de los archivos. |
| Listas manuales y carpetas de listas | Sí | Conservan su orden y jerarquía. |
| Listas inteligentes | Sí | Incluye reglas anidadas (grupos *todas* / *cualquiera*) y tipo de medio. |
| Archivos `.m4p` con DRM (FairPlay) | No reproducibles | No pueden sonar en software libre sin DRM. |
| Pistas de suscripción de Apple Music | No | Son pistas alquiladas con DRM; no existen como audio libre local. |

> **Importante:** si usted también tiene un iPod con música que ya no está en su computadora, **no sincronice el iPod todavía**. Haga primero un respaldo completo del iPod y rescate sus archivos antes de escribir nada en él.
