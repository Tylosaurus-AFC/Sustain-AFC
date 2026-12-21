# Wrapped (tu historia de escucha)

**Wrapped** convierte tu historial de escucha en una serie de láminas verticales (totales, artistas y canciones favoritas, horas pico, rachas, mapa de calor…), calculadas por completo en tu equipo.

- **De dónde sale:** de las reproducciones con fecha que Sustain registra por sí mismo (las de este equipo y las leídas de un iPod sincronizado). Los contadores importados de otros programas no traen fecha y **no se inventan**: una biblioteca con poco historial da un Wrapped corto.
- **Filtros:** *Todo*, *Año*, *Mes* o un *Rango* a tu medida. Cada lámina se recalcula al instante.
- **Carátulas:** el emblema de cada artista usa la carátula de su álbum más escuchado, tomada de tus archivos. No se descargan fotos.
- **Privado por diseño:** un pequeño servidor escucha solo en `127.0.0.1` (puerto aleatorio) mientras la vista está abierta. No se sube nada ni hace falta cuenta. Esta función no escribe en tu biblioteca ni en tus archivos; la base se abre en solo lectura.
- **Filtro de ruido:** se omiten ráfagas de muchas reproducciones en segundos, bucles con cadencia de máquina y pistas ambientales repetidas 30 o más veces en un día (típico de importaciones masivas o sonidos para dormir).

## Cómo abrirlo

- Desde la fila **Wrapped** de la barra lateral (sección Biblioteca), desde **☰ → Wrapped**, o ejecutando `sustain-afc --wrapped` en una terminal.
- Si tu compilación incluye vista web integrada (WebKitGTK), la historia se abre dentro de la ventana. Las compilaciones sin ella (como el `.deb` público estándar) la abren en tu navegador, y el servidor se cierra solo cerca de un minuto después de cerrar la pestaña.

![Fila Wrapped en la barra lateral del paquete público, con el botón «Abrir en el navegador»](../assets/capturas/wrapped-fila.png)

![Portada del Wrapped en el navegador, con historial ficticio](../assets/capturas/wrapped-web.png)

![Lámina «Mapa de calor» del Wrapped, con historial ficticio](../assets/capturas/wrapped-web-5.png)

## Límites conocidos

- Las láminas siguen el idioma de la aplicación (español o inglés; cualquier otro idioma usa inglés) y las fechas se muestran en la zona horaria de tu navegador.
- Las duraciones vienen de tu biblioteca; las pistas sin duración cuentan como 3,5 minutos al escalonar las repeticiones de un mismo evento.
