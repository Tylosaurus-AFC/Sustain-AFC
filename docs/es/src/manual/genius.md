# Genius y Genius Mixes

**Genius** construye listas a partir de una canción semilla, y **Genius Mixes** genera estaciones por afinidad musical. Tanto la selección como la reproducción usan datos locales ya preparados. La actualización opcional con Last.fm envía nombres de artistas y títulos, pero puedes omitirla por completo.

## Preparar los datos

Después de importar tu música, ejecuta el ayudante incluido en el paquete Debian:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh
# Sin ninguna consulta de red, incluso la primera vez:
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline
```

El script lee `library.sqlite` desde `~/.local/share/sustain-afc` (o `$XDG_DATA_HOME/sustain-afc`) y genera `genius-datos.json` junto con el grafo local `genius-sustain/`. No modifica la biblioteca, la música ni el iPod. Conviene completar antes el análisis acústico desde la app, aunque también admite canciones sin analizar y bibliotecas vacías.

Si quieres enriquecer afinidades, el ayudante usa la `api_key` de tu archivo `lastfm.json` (en `~/.config/sustain-afc` o `$XDG_CONFIG_HOME/sustain-afc`, la misma configuración de la app) o la variable `LASTFM_API_KEY`. No necesita sesión activa ni envía scrobbles. Si faltan credenciales o falla la consulta, usa la caché local `~/.cache/sustain-afc/lastfm-similares.json` (o su raíz XDG). Sin caché de Last.fm solo se usan metadatos y acústica local, lo que puede reducir la cobertura.

Para otra biblioteca o una sesión `--local-scope`, indica las rutas explícitas:

```bash
bash /usr/lib/sustain-afc/genius/genius_actualizar.sh --offline \
  --database /ruta/sustain.sqlite --data-dir /ruta/auxiliary \
  --config-dir /ruta/config --cache-dir /ruta/cache
```

La app pasa automáticamente sus rutas efectivas cuando actualiza después de agregar canciones. Los respaldos y `genius-actualizar.log` quedan en la raíz de datos elegida. Consulta `/usr/share/doc/sustain-afc/genius.md` para ver el inventario, las variables y las pruebas. Preparar el grafo no habilita la escritura del iPod: los seguros y la vista previa siguen vigentes.

## Cómo usar una lista Genius

![Panel lateral de Genius con canciones parecidas a una pista semilla ficticia](../assets/capturas/genius-panel.png)

1. Selecciona una canción en tu biblioteca.
2. Haz clic derecho y elige **Iniciar Genius** (o abre el panel lateral de Genius).
3. Sustain-AFC combina atributos acústicos y metadatos locales (género, familia de género, tempo, energía, época y afinidad de artista) para armar una lista compatible, con topes por artista para evitar repeticiones.
4. Puedes guardar el resultado como una lista normal o refrescarlo para variar la selección.

## Genius Mixes

Los **Genius Mixes** agrupan automáticamente tu colección en mezclas temáticas listas para reproducir sin fin, como estaciones de radio hechas solo con tu propia música.

- Abre **Mezclas Genius** desde la barra lateral o el menú correspondiente.
- Cada mezcla muestra un mosaico de portadas representativas; haz clic para empezar a escuchar.

## Genius en tu iPod

Si sincronizas un iPod compatible (como el iPod Classic o el iPod nano 6G), Sustain-AFC puede exportar tablas de Genius adaptadas a las canciones presentes en ese dispositivo. Aplica topes por artista sobre el subconjunto real del iPod para reducir repeticiones y listas insuficientes; el resultado final depende del catálogo y del firmware.

> Para ver qué modelos de iPod admiten Genius y su nivel de verificación, consulta la [Matriz de compatibilidad](../compatibilidad.md).
