# Last.fm integrado

Sustain-AFC incluye soporte nativo para **Last.fm** sin necesidad de demonios ni scripts externos. Es estrictamente opcional: si no conecta una cuenta, la aplicación nunca se comunica con Last.fm.

## Configurar su cuenta

1. Abra **Preferencias → En línea** (sección **Last.fm**).
2. Pulse **Conectar con Last.fm**. Se abrirá su navegador web para autorizar la aplicación en el sitio oficial de Last.fm.
3. Una vez autorizado, regrese a Sustain-AFC para completar la vinculación. La llave de sesión se guarda de forma segura en el llavero del sistema (`libsecret` / `secret-tool`), nunca en texto plano.

![Sección de Last.fm en Preferencias → En línea](../assets/capturas/preferencias-lastfm.png)

## Qué envía y cómo funciona

- **Reproduciendo ahora (*Now Playing*):** opcional, avisa a Last.fm qué canción está sonando en este momento.
- **Scrobble inmediato:** registra la canción cuando supera el umbral habitual de escucha.
- **Cola sin conexión (SQLite):** si usted escucha música sin internet, las reproducciones se guardan en una cola local y se envían automáticamente en lotes de hasta 50 cuando vuelva la conexión.
- **Reproducciones del iPod:** al leer las estadísticas de su iPod, las escuchas nuevas se encolan también para Last.fm evitando reenvíos duplicados.
- **Omitir silencio local y notas de voz:** puede omitir reproducciones con volumen en silencio; además, las *Notas de voz* y los *Podcasts* no se envían.

En la misma pantalla de **Preferencias → En línea** verá el estado de conexión, cuántos scrobbles quedan pendientes en cola, el último envío realizado y el botón para **Desconectar** cuando lo desee.
