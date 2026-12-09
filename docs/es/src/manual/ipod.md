# Sincronización con iPod

Esta es una de las funciones más delicadas de Sustain-AFC y, por eso, está diseñada con **valores por omisión conservadores**: nunca escribe en su iPod al enchufarlo y siempre le muestra una vista previa antes de aplicar cambios.

> **Antes de empezar:** revise la [Matriz de compatibilidad](../compatibilidad.md) para confirmar el estado de su modelo exacto de iPod (Classic, nano 6G, shuffle 4G). Mantenga siempre un respaldo externo de su música.

## 1. Conectar el iPod

1. Conecte el iPod por USB a su equipo Linux.
2. Espere a que el escritorio lo monte como unidad USB.
3. En la barra lateral izquierda de Sustain-AFC aparecerá el dispositivo en la sección **Dispositivos** con su nombre, modelo, capacidad y espacio libre.

![Panel de dispositivo iPod en Sustain-AFC](../assets/capturas/panel-ipod.png)

## 2. Leer estadísticas sin escribir nada

Al seleccionar su iPod puede importar hacia la biblioteca las **reproducciones, saltos y estrellas** que usted registró mientras escuchaba música fuera de casa. Esta operación lee los archivos de estadísticas del iPod (`Play Counts`, `iTunesStats`, etc.) y actualiza su base SQLite local sin modificar las canciones del iPod.

## 3. Configurar qué se sincroniza

En las pestañas del panel del dispositivo puede elegir:

- **Música:** toda la biblioteca o listas seleccionadas (incluyendo listas inteligentes).
- **Conversión al vuelo:** si su biblioteca tiene FLAC o ALAC y quiere que quepa más música en el iPod, elija convertir automáticamente a AAC (por ejemplo, 256 kbps o 192 kbps) usando una caché local sin tocar sus archivos originales.
- **Sound Check:** proyecta el nivel de volumen para que el iPod suene parejo sin doble atenuación.
- **VoiceOver (iPod shuffle 4G):** genera los anuncios de voz de títulos y listas que requiere el shuffle.
- **Podcasts, audiolibros, videos musicales e Info** (contactos, calendarios y notas en modelos compatibles).

## 4. Vista previa obligatoria

Antes de escribir, pulse **Vista previa** (o revise el plan de sincronización). Verá exactamente:

- Cuántas canciones se van a copiar y cuántas requieren conversión.
- Cuántas canciones se van a quitar del iPod (con aviso explícito).
- El espacio estimado resultante y si se requiere sustitución por pico de espacio (especialmente útil en dispositivos de poca capacidad como el iPod nano 6G).

## 5. Respaldo automático y sincronización

Al confirmar **Sincronizar**:

1. Sustain-AFC guarda automáticamente un **respaldo previo** de la base de datos del iPod en su computadora.
2. Copia o transcodifica las pistas nuevas, actualiza las carátulas, escribe la base de datos del modelo correspondiente (incluyendo firma HashAB en el nano 6G) y verifica el resultado.
3. Cuando termine, use el botón **Expulsar** antes de desconectar el cable USB.

Si algo sale mal o usted se arrepiente, puede restaurar la base de datos del iPod desde el respaldo guardado antes de esa sincronización.
