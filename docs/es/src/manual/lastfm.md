# Last.fm integrado

Sustain-AFC incluye soporte nativo para **Last.fm**, sin demonios ni scripts externos. Es completamente opcional: si no conectas una cuenta, la aplicación nunca se comunica con Last.fm.

Para guardar la sesión necesitas instalar `libsecret-tools` y un llavero compatible (por ejemplo, `gnome-keyring`). Son requisitos opcionales de esta integración.

## Configurar tu cuenta

1. Abre **Preferencias → En línea** (sección **Last.fm**).
2. Pulsa **Conectar**. Se abrirá tu navegador para autorizar la aplicación en el sitio oficial de Last.fm.
3. Cuando autorices el acceso, vuelve a Sustain-AFC y pulsa **Ya autoricé** para completar la vinculación. La llave de sesión se guarda en el llavero del sistema (`libsecret` / `secret-tool`), nunca en texto plano.

![Sección de Last.fm en Preferencias → En línea](../assets/capturas/preferencias-lastfm.png)

## Qué envía y cómo funciona

- **Reproduciendo ahora (*Now Playing*):** opcional; avisa a Last.fm qué canción está sonando en ese momento.
- **Scrobble inmediato:** registra la canción cuando supera el umbral habitual de escucha.
- **Cola sin conexión (SQLite):** si escuchas música sin internet, las reproducciones se guardan en una cola local y se envían solas en lotes de hasta 50 cuando vuelve la conexión.
- **Reproducciones del iPod:** al leer las estadísticas de tu iPod, las escuchas nuevas también se encolan para Last.fm sin reenvíos duplicados.
- **Omitir silencio local y notas de voz:** puedes omitir reproducciones con el volumen silenciado; además, las *Notas de voz* y los *Podcasts* nunca se envían.

En **Preferencias → En línea** verás el estado de conexión, cuántos scrobbles quedan pendientes, el último envío realizado y el botón **Desconectar** por si quieres desvincular tu cuenta.
