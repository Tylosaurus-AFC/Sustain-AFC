# Wrapped (tu historia de escucha)

**Wrapped** convierte tu propio historial en una serie de láminas verticales (totales, artistas y canciones favoritas, horas pico, rachas, mapa de calor…), calculadas por completo en tu equipo.

- **De dónde sale:** de las reproducciones con fecha que Sustain registra por sí mismo (el historial: reproducciones de este equipo y las leídas de un iPod sincronizado). Los contadores importados de otros programas no traen fecha y **no se inventan**: una biblioteca con poco historial da un Wrapped corto.
- **Filtros:** *Todo*, *Año*, *Mes* o un *Rango* a tu medida; cada lámina se recalcula al instante.
- **Carátulas:** el emblema de cada artista usa la carátula de su álbum más escuchado, tomada de tus propios archivos. No se descargan fotos.
- **Privado por diseño:** un pequeño servidor escucha solo en `127.0.0.1` (puerto aleatorio) mientras la vista está abierta. No se sube nada ni hace falta cuenta. Esta función no escribe en tu biblioteca ni en tus archivos; la base se abre en solo lectura.
- **Filtro de ruido:** se omiten ráfagas de muchas reproducciones en segundos, bucles con cadencia de máquina y pistas ambientales repetidas 30 o más veces en un día (típico de importaciones masivas o sonidos para dormir).

## Cómo abrirlo
- Fila **Wrapped** de la barra lateral (sección Biblioteca), **☰ → Wrapped**, o `sustain --wrapped` desde una terminal.
- Si tu compilación incluye la vista web integrada (WebKitGTK), la historia se abre dentro de la ventana. Las compilaciones sin ella (por ejemplo el `.deb` público estándar) la abren en tu navegador; el servidor se cierra solo cerca de un minuto después de cerrar la pestaña.

## Límites conocidos
- Las láminas están escritas en inglés y las fechas se muestran en la zona horaria de tu navegador.
- Las duraciones vienen de tu biblioteca; las pistas sin duración cuentan como 3,5 minutos al escalonar las repeticiones de un mismo evento.
