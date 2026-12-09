# Genius y Genius Mixes

<<<<<<< HEAD
**Genius** construye listas a partir de una canción semilla, y **Genius Mixes** genera estaciones por afinidad musical. La selección y reproducción usan datos locales ya preparados. La actualización opcional de Last.fm envía nombres de artistas y títulos; puede omitirla por completo.

## Preparar los datos

Después de importar música, ejecute el ayudante incluido en el paquete Debian:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh
# Sin ninguna consulta de red, incluso la primera vez:
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
```

Lee `library.sqlite` de `~/.local/share/sustain-afc` (o `$XDG_DATA_HOME/sustain-afc`) y genera `genius-datos.json` y el grafo local `genius-sustain/`. No escribe la biblioteca, la música ni el iPod. Conviene completar el análisis acústico desde la app, aunque admite canciones sin analizar y bibliotecas vacías.

Para enriquecer afinidades usa la `api_key` de su propio `lastfm.json`, en `~/.config/sustain-afc` o `$XDG_CONFIG_HOME/sustain-afc`, la misma configuración de la app. También acepta `LASTFM_API_KEY`. No necesita sesión ni enviar scrobbles. Si faltan credenciales o falla la consulta, usa la caché local `~/.cache/sustain-afc/lastfm-similares.json` (o su raíz XDG). Sin caché de Last.fm solo contribuyen metadatos y acústica local; la cobertura puede ser menor.

Para otra biblioteca o una sesión `--local-scope`, indique las rutas explícitas:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline \
  --database /ruta/sustain.sqlite --data-dir /ruta/auxiliary \
  --config-dir /ruta/config --cache-dir /ruta/cache
```

La app pasa automáticamente sus rutas efectivas al actualizar después de agregar canciones. Los respaldos y `genius-actualizar.log` quedan en la raíz de datos elegida. Consulte `/usr/share/doc/sustain-afc/genius.md` para el inventario, variables y pruebas. Preparar el grafo no habilita la escritura del iPod; siguen aplicando los seguros y la vista previa.
=======
**Genius** construye listas coherentes a partir de una canción semilla, y **Genius Mixes** genera estaciones continuas por afinidad musical. A diferencia del servicio histórico de Apple, en Sustain-AFC todo funciona **100 % en local y sin conexión**, sin enviar tu biblioteca a ningún servidor externo.
>>>>>>> afc/editorial

## Cómo usar una lista Genius

1. Selecciona una canción en tu biblioteca.
2. Haz clic derecho y elige **Iniciar Genius** (o abre el panel lateral de Genius).
3. Sustain-AFC analiza los atributos acústicos y metadatos locales (género, familia de género, tempo, energía, época, afinidad de artista) y arma una lista de canciones compatibles con topes por artista para evitar repeticiones.
4. Puedes guardar el resultado como una lista normal o refrescarlo para variar la selección.

## Genius Mixes

Los **Genius Mixes** agrupan automáticamente tu colección en mezclas temáticas listas para reproducir sin fin (como estaciones de radio hechas solo con tu propia música).

- Abre **Mezclas Genius** desde la barra lateral o el menú correspondiente.
- Cada mezcla muestra un mosaico de portadas representativas; haz clic para empezar a escuchar.

## Genius en tu iPod

Si sincronizas un iPod compatible (como el iPod Classic o el iPod nano 6G), Sustain-AFC puede exportar las tablas de Genius adaptadas específicamente a las canciones presentes en ese dispositivo, aplicando topes por artista sobre el subconjunto real del iPod para reducir repeticiones y listas insuficientes; el resultado depende del catálogo y del firmware.

> Para ver qué modelos de iPod admiten Genius y en qué nivel de verificación se encuentran, consulta la [Matriz de compatibilidad](../compatibilidad.md).
