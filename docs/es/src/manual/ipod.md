# Sincronización con iPod

La escritura en el iPod está **desactivada por omisión**: conectar un dispositivo no autoriza cambios. Antes de empezar, consulta la [Matriz de compatibilidad](../compatibilidad.md). Cada modelo y función tiene su propio nivel de evidencia, y sincronizar una base no prueba toda la experiencia de reproducción.

## Conectar y configurar

1. Conecta el iPod por USB y espera a que Linux lo monte como unidad de almacenamiento.
2. Selecciónalo en **Dispositivos**, en la barra lateral.
3. Revisa las pestañas disponibles para tu modelo y elige música o listas. Podcasts, audiolibros, videos, fotos e Info dependen del modelo y tienen validación independiente.
4. Antes de permitir cambios, haz un respaldo externo y rescata cualquier canción que solo exista en el iPod.
5. En **Resumen**, activa **Permitir cambios en los iPods (se requiere un respaldo)** cuando decidas escribir. Es un permiso persistente; desactívalo al terminar si quieres volver al modo sin escritura.

![Panel de un iPod classic en la pestaña Resumen, con la escritura desactivada](../assets/capturas/panel-ipod.png)

Ten en cuenta las diferencias entre modelos:

- El shuffle no tiene valoraciones con estrellas ni Genius nativo; en él las listas inteligentes se copian como listas normales ya evaluadas.
- Classic y nano usan perfiles de audio distintos, por lo que no todos muestran las mismas opciones de conversión.
- La caché de conversión conserva siempre tus archivos originales.

## Confirmar y sincronizar

Pulsa **Sincronizar** (o **Aplicar** en modo manual). La ventana de confirmación muestra qué archivos se agregarán, reemplazarán o quitarán; no existe un botón general separado llamado «Vista previa».

Al confirmar, Sustain-AFC crea un **respaldo completo y verificado del volumen**, fuera del iPod, antes de aplicar cambios. Por omisión se guarda en `~/.local/share/sustain-afc/ipod-backups/` (respeta `XDG_DATA_HOME`). Necesitas espacio suficiente para esa copia, incluida la música. Si el respaldo falla, la sincronización se detiene.

Durante la sincronización se leen primero las estadísticas disponibles del dispositivo para sumarlas a SQLite antes de actualizar el catálogo. Este flujo puede escribir marcas de lectura en el iPod, por lo que no es una importación de solo lectura. Las reproducciones y saltos dependen del formato del modelo; las estrellas no están disponibles en shuffle.

La sincronización conserva juegos, partidas y autorizaciones. El respaldo no es un restaurador de firmware y no existe un botón general para deshacer toda una sincronización: no copies una base antigua sobre archivos ya modificados sin verificar su coherencia.

Al terminar, usa **Expulsar** antes de desconectar el iPod.
