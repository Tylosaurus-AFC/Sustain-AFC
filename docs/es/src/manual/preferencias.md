# Preferencias

Abre **Preferencias** con el botón de ajustes o `Ctrl+,`. En el paquete público, los cambios se guardan en `~/.config/sustain-afc/settings.toml`, o bajo `$XDG_CONFIG_HOME/sustain-afc/` si configuraste esa variable con una ruta absoluta.

![Ventana de Preferencias de Sustain-AFC](../assets/capturas/preferencias.png)

Las seis pestañas son:

- **General:** **Apariencia** (**Seguir al sistema**, **Claro** u **Oscuro**); visibilidad de Duplicados, Estadísticas y onda de reproducción; ajustes de importación de CD.
- **Reproducción:** salida de audio, reproducción sin pausas, fundido, nivelación de volumen y aleatorio inteligente.
- **Compartir:** biblioteca DAAP en red local; confirma los cambios con **Aplicar ajustes de compartir**.
- **En línea:** descargas opcionales de carátulas, etiquetas y letras, además de la conexión a Last.fm.
- **Dispositivos:** información general sobre dispositivos; las opciones de cada iPod están en su panel de la barra lateral.
- **Avanzado:** ubicación de la biblioteca, organización, **Analizar**, carpetas excluidas, carpeta de entrada, análisis de audio e información de versión y licencia.

## Opciones fuera de la ventana

- **Escritura de etiquetas:** está desactivada por omisión. Para habilitarla, cierra la aplicación y escribe `write_file_tags = true` en la sección `[safety]` de `settings.toml` (edita la sección existente si ya aparece). El parámetro `--no-tocar-archivos` fuerza que las ediciones se queden solo en SQLite.
- **Escritura en iPods:** es un permiso separado y se activa en la pestaña **Resumen** del dispositivo.
