# Last.fm integrado

Para guardar la sesión, instala `libsecret-tools` y un llavero compatible (por ejemplo, `gnome-keyring`). Son requisitos opcionales de esta integración.

Sustain-AFC incluye soporte nativo para **Last.fm** sin necesidad de demonios ni scripts externos. Es estrictamente opcional: si no conectas una cuenta, la aplicación nunca se comunica con Last.fm.

## Configurar tu cuenta

1. Abre **Preferencias → En línea** (sección **Last.fm**).
2. Pulsa **Conectar**. Se abrirá tu navegador web para autorizar la aplicación en el sitio oficial de Last.fm.
3. Una vez que autorices el acceso, regresa a Sustain-AFC y pulsa **Ya autoricé** para completar la vinculación. La llave de sesión se guarda de forma segura en el llavero del sistema (`libsecret` / `secret-tool`), nunca en texto plano.

![Sección de Last.fm en Preferencias → En línea](../assets/capturas/preferencias-lastfm.png)

## Qué envía y cómo funciona

- **Reproduciendo ahora (*Now Playing*):** opcional, avisa a Last.fm qué canción está sonando en este momento.
- **Scrobble inmediato:** registra la canción cuando supera el umbral habitual de escucha.
- **Cola sin conexión (SQLite):** si escuchas música sin internet, las reproducciones se guardan en una cola local y se envían automáticamente en lotes de hasta 50 cuando vuelva la conexión.
- **Reproducciones del iPod:** al leer las estadísticas de tu iPod, las escuchas nuevas se encolan también para Last.fm evitando reenvíos duplicados.
- **Omitir silencio local y notas de voz:** puedes omitir reproducciones con volumen en silencio; además, las *Notas de voz* y los *Podcasts* no se envían.

En la misma pantalla de **Preferencias → En línea** verás el estado de conexión, cuántos scrobbles quedan pendientes en cola, el último envío realizado y el botón para **Desconectar** cuando lo desees.
