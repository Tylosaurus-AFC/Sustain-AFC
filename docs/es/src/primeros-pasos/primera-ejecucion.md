# Primera ejecución

Al abrir Sustain-AFC por primera vez verás una ventana limpia: la barra lateral a la izquierda, el área principal en el centro y los controles de reproducción arriba. La biblioteca estará vacía hasta que le indiques dónde está tu música.

![Pantalla de primera ejecución de Sustain-AFC](../assets/capturas/primera-ejecucion.png)

## Paso 1: Elegir la carpeta de tu biblioteca

1. Abre **Preferencias** con el botón de ajustes o `Ctrl+,`.
2. Ve a la pestaña **Avanzado**.
3. En **Ubicación de la biblioteca**, pulsa el selector de carpeta y elige dónde guardas tus archivos de audio.

## Paso 2: Entender los dos modos de biblioteca

El interruptor **Mantener organizada la carpeta de la biblioteca** (en **Preferencias → Avanzado**) define cómo trata Sustain-AFC tus archivos:

- **Apagado** *(por omisión)*: lee e indexa tus canciones donde ya están, sin moverlas ni renombrarlas. La escritura de etiquetas tiene un permiso aparte, también desactivado por omisión. Es la opción más segura si ya tienes tu propio orden de carpetas o si tu música está en un disco de solo lectura.
- **Encendido**: copia los archivos nuevos dentro de la carpeta de la biblioteca con la estructura `Artista/Álbum/NN Título.ext` y reorganiza los existentes en segundo plano.

Si tienes dudas, déjalo apagado. Puedes cambiarlo más adelante.

## Paso 3: Escanear por primera vez

Pulsa **Analizar** en **Preferencias → Avanzado**. El escaneo corre en segundo plano para no congelar la interfaz; verás el progreso en la barra inferior y podrás cancelarlo si hace falta.

Mientras escanea:

- Lee etiquetas (título, artista, álbum, año, género, número de pista, carátula incrustada) y propiedades técnicas (duración, tasa de bits).
- Guarda todo en la base de datos SQLite local.
- Omite automáticamente las carpetas excluidas (por omisión `iTunes/iTunes Media/Downloads` y `iTunes/iTunes Media/Podcasts`).

Cuando termine, tus canciones aparecerán en **Biblioteca → Canciones** y tus discos en **Biblioteca → Álbumes**.
