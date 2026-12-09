# Primera ejecución

Al abrir Sustain-AFC por primera vez verá una ventana limpia con la barra lateral a la izquierda, el área principal en el centro y los controles de reproducción arriba. La biblioteca estará vacía hasta que usted le indique dónde vive su música.

![Pantalla de primera ejecución de Sustain-AFC](../assets/capturas/primera-ejecucion.png)

## Paso 1: Elegir la carpeta de su biblioteca

1. Abra el menú principal (**≡**) en la esquina superior derecha y elija **Preferencias** (o presione `Ctrl+,`).
2. Vaya a la pestaña **Biblioteca**.
3. En **Carpeta de la biblioteca**, pulse el selector de carpeta y elija el directorio donde guarda sus archivos de audio.

## Paso 2: Entender los dos modos de biblioteca

Justo debajo encontrará una casilla clave. Por omisión, Sustain-AFC usa el modo conservador:

- **No tocar mis archivos** *(por omisión)*: Sustain-AFC lee e indexa sus canciones en el lugar donde ya están. **Nunca mueve, renombra ni copia archivos.** Es la opción más segura si usted ya tiene su propio orden de carpetas o si su música está en un disco de solo lectura.
- **Mantener mi biblioteca organizada**: Sustain-AFC copia los archivos nuevos dentro de la carpeta de la biblioteca siguiendo la estructura `Artista/Álbum/NN Título.ext` y reorganiza los existentes en segundo plano.

Si tiene dudas, déjelo en **No tocar mis archivos**. Puede cambiarlo más adelante cuando quiera.

## Paso 3: Escanear por primera vez

Pulse **Escanear biblioteca** en **Preferencias → Biblioteca**. El escaneo corre en segundo plano para no congelar la interfaz; verá el progreso en la barra inferior y podrá cancelarlo si hace falta.

Mientras escanea:

- Lee etiquetas (título, artista, álbum, año, género, número de pista, carátula incrustada) y propiedades técnicas (duración, bitrate).
- Guarda todo en su base de datos SQLite local.
- Omite automáticamente las carpetas excluidas (por omisión `iTunes/iTunes Media/Downloads` y `iTunes/iTunes Media/Podcasts`).

Cuando termine, sus canciones aparecerán en **Biblioteca → Canciones** y sus discos en **Biblioteca → Álbumes**.
