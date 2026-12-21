// Wrapped — láminas nuevas (investigación: puntos 4 y 5) + cuestionarios. Cada función devuelve una lámina o null si no hay datos.
import { esc, C, PAL, hash, rng, fondoBase, cab, aros, contar, dosLineas, retrato, snorm } from "./laminas.js";
import { MESES, horaTxt, fechaCorta, diaTxt, num } from "./datos.js";

/** Orden narrativo (tabla del punto 5). Lo que no esté aquí va al final antes de la tarjeta. */
export const ORDEN = ["portada", "extremos", "horas", "previo", "diversidad", "calor", "racha", "silencio", "dispositivos", "exclusivo", "hora", "semana", "madrugada",
  "aura", "animoDia", "mesAnimo", "fases", "recuerdo1", "recuerdo2", "recuerdo3", "maraton", "nuevos", "regreso", "album", "flechazo", "carrera", "quizHabitos", "artistas",
  "quizTop", "canciones", "lealtad", "maratonArt", "vinculos", "sesion", "hoy", "tiempo", "arquetipo", "personalidad", "cierre", "ticket", "festival", "roast", "creditos"];

const blk = (top, html, extra = "") => `<div style="position:absolute;left:72px;right:72px;top:${top}px;${extra}">${html}</div>`;
const fd = (dia) => new Date(dia * 86400000).toLocaleDateString("en-US", { timeZone: "UTC", month: "long", day: "numeric" });
const fdy = (dia) => new Date(dia * 86400000).toLocaleDateString("en-US", { timeZone: "UTC", month: "long", day: "numeric", year: "numeric" });
const DSEM = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const hhmm = (s) => { const h = Math.floor(s / 3600), m = Math.round((s % 3600) / 60); return h ? `${h} h ${m} min` : `${m} min`; };
const lam = (S, kick, fondo, cuerpo) => `<div class="lam">${fondo}${cab(S, kick)}${cuerpo}</div>`;
const titulo = (t, d = 100, sz = 96) => blk(290, `<div class="t-gran sube" style="--d:${d};font-size:${sz}px">${t}</div>`);
const nCap = (s) => s[0].toUpperCase() + s.slice(1);

export function nuevas(S, D, { art, pista }) {
  const E = S.E || {}, L = [];
  const add = (x) => x && L.push(x);
  const dato = (id, nombre, dur, html, despues) => ({ id, nombre, dur, html, despues });

  // ─ Primera y última
  add(dato("extremos", "First and last", 8000, () => {
    const a = pista(E.primera.p), b = pista(E.ultima.p);
    const bloque = (k, t, p, d, col) => `<div class="sube" style="--d:${d};margin-bottom:60px"><div class="t-kicker" style="color:${col}">${k}</div><div class="t-gran" style="font-size:78px;margin-top:20px;line-height:1">${esc(dosLineas(p[1], 36))}</div><div class="t-cuerpo gris" style="margin-top:12px">${esc(art(p[0]))}</div><div class="mono" style="font-size:28px;margin-top:14px;color:#cfcdc7">${esc(fechaCorta(t))}</div></div>`;
    return lam(S, "OPEN AND CLOSE", fondoBase(50, 40, C.rosa, 0.18), titulo("How it began<br>and how it ended") + blk(740, bloque("THE FIRST", E.primera.t, a, 500, C.lima) + bloque("THE LAST", E.ultima.t, b, 1300, C.ambar)));
  }));

  // ─ Comparativa vs periodo anterior
  if (E.previo && E.previo.n > 0) add(dato("previo", "Versus the previous period", 7500, () => {
    const d = ((S.n - E.previo.n) / E.previo.n) * 100, da = S.artistasN - E.previo.artistas, sube = d >= 0;
    return lam(S, "COMPARISON", fondoBase(50, 50, sube ? C.lima : C.cobalto, 0.16), titulo("Versus the<br>previous period") +
      blk(760, `<div class="t-cond sube" style="--d:400;font-size:300px;color:${sube ? C.lima : C.cobalto}">${sube ? "+" : "−"}${Math.abs(d) >= 100 ? Math.round(Math.abs(d)) : Math.abs(d).toFixed(0)}<span style="font-size:150px">%</span></div>
        <div class="t-cuerpo sube" style="--d:800;margin-top:24px">${sube ? "You listened more" : "You listened less"}: <b>${num(S.n)}</b> plays versus <b>${num(E.previo.n)}</b>.</div>
        <div class="t-cuerpo gris sube" style="--d:1100;margin-top:20px">${da >= 0 ? `You explored ${num(da)} more artists` : `You went through ${num(-da)} fewer artists`} than back then.</div>`));
  }));

  // ─ Diversidad
  add(dato("diversidad", "Diversity", 7500, () => lam(S, "DIVERSITY", fondoBase(50, 45, C.cobalto, 0.18), titulo("Through<br>your ears") +
    blk(700, [["artists", S.artistasN, C.ambar], ["songs", S.pistasN, C.lima], ["albums", E.albumesN, C.rosa]].map(([k, v, col], i) => `<div class="sube" style="--d:${400 + i * 300};display:flex;align-items:baseline;gap:30px;margin-bottom:34px;border-bottom:1px solid #ffffff14;padding-bottom:26px"><div class="t-cond" style="font-size:190px;color:${col};min-width:520px">${num(v)}</div><div class="t-gran" style="font-size:62px">${k}</div></div>`).join("") +
      `<div class="t-cuerpo gris sube" style="--d:1500;margin-top:10px">Average: <b>${E.promPista.toFixed(1)}</b> plays per song. ${E.promPista > 3 ? "You like to repeat what you love." : "You like to try everything."}</div>`))));

  // ─ Silencio más largo
  if (E.silencio && E.silencio.dias >= 3) add(dato("silencio", E.silencio.dias > 120 ? "Your big pause" : "Your longest silence", 7000, () => { const gran = E.silencio.dias > 120;
    return lam(S, gran ? "BIG PAUSE" : "SILENCE", fondoBase(50, 50, C.gris, 0.10), titulo(gran ? "Your big<br>pause" : "Your longest<br>silence") +
    blk(780, `<div class="t-cond sube" style="--d:400;font-size:360px;color:${C.gris}">${num(E.silencio.dias)}</div><div class="t-gran sube" style="--d:700;font-size:96px">days ${gran ? "with no record" : "without music"}</div>
      <div class="t-cuerpo sube" style="--d:1100;margin-top:36px">From <b>${esc(fdy(E.silencio.desde))}</b><br>to <b>${esc(fdy(E.silencio.hasta))}</b>.<br><span class="gris">${gran ? "No plays recorded in that stretch: another player, or not tracked?" : "Vacation, broken headphones, or just life happening?"}</span></div>`));
  }));

  // ─ Artista exclusivo de un dispositivo
  const nomCli = { lastfm: "Last.fm", "multi-scrobbler": "your YouTube Music bot", Laptop: "your computer", iPod: "your iPod", "": "another source" };
  if (E.exclusivo) add(dato("exclusivo", "One device's territory", 7000, () => lam(S, "TERRITORY", fondoBase(50, 40, C.ambar, 0.16), titulo("Exclusive<br>territory") +
    blk(740, `<div style="display:flex;justify-content:center" class="zoom"><div style="--d:400">${retrato(D, art(E.exclusivo.a), 380)}</div></div><div class="t-gran sube" style="--d:900;font-size:84px;text-align:center;margin-top:44px">${esc(dosLineas(art(E.exclusivo.a), 24))}</div>
      <div class="t-cuerpo sube" style="--d:1200;text-align:center;margin-top:24px"><b class="lima">${Math.round(E.exclusivo.pct * 100)} %</b> of its plays came through <b>${esc(nomCli[D.clientes[E.exclusivo.c]] ?? D.clientes[E.exclusivo.c])}</b>.</div>`))));

  // ─ Días de la semana
  add(dato("semana", "Days of the week", 7500, () => {
    const mx = Math.max(...S.semana), prom = S.n / 7, k = S.semana.indexOf(mx), pct = Math.round((mx / prom - 1) * 100);
    return lam(S, "WEEK", fondoBase(50, 55, C.ambar, 0.16), titulo(`<span class="lima">${DSEM[k]}</span>s<br>are your thing`) +
      `<svg style="position:absolute;left:72px;top:760px" width="936" height="800" viewBox="0 0 936 800">${S.semana.map((v, i) => { const h = Math.max(8, (v / mx) * 560), x = i * 134 + 12; return `<rect class="crece" x="${x}" y="${640 - h}" width="108" height="${h}" rx="18" fill="${i === k ? C.lima : C.ambar}" fill-opacity="${i === k ? 1 : 0.5}" style="animation-delay:${400 + i * 110}ms"/><text x="${x + 54}" y="700" text-anchor="middle" font-family="Maple Mono" font-size="30" fill="#8C8F96">${DSEM[i].slice(0, 3)}</text>`; }).join("")}</svg>` +
      blk(1620, `<div class="t-cuerpo sube" style="--d:1500;text-align:center">${pct > 3 ? `<b class="lima">${pct}%</b> above your average.` : "You spread your music almost evenly across the week."}</div>`));
  }));

  // ─ Canción de las 3 de la mañana
  if (E.madrugada && E.madrugada.n >= 3) add(dato("madrugada", "The 3 AM song", 7500, () => { const p = pista(E.madrugada.p);
    return lam(S, "AFTER MIDNIGHT", fondoBase(50, 35, C.cobalto, 0.26), titulo("When everyone<br>sleeps…") +
      `<svg class="zoom" style="--d:500;position:absolute;left:340px;top:700px" width="400" height="400" viewBox="0 0 100 100"><circle cx="50" cy="50" r="46" fill="none" stroke="#ffffff22" stroke-width="1.2"/><path d="M58 22a28 28 0 1 0 16 48 24 24 0 0 1-16-48z" fill="${C.alu}"/><g fill="${C.lima}"><circle cx="76" cy="30" r="1.8"/><circle cx="84" cy="48" r="1.2"/><circle cx="24" cy="70" r="1.4"/></g></svg>` +
      blk(1180, `<div class="t-gran sube" style="--d:900;font-size:86px;line-height:1;text-align:center">${esc(dosLineas(p[1], 32))}</div><div class="t-cuerpo gris sube" style="--d:1100;text-align:center;margin-top:14px">${esc(art(p[0]))}</div><div class="t-cuerpo sube" style="--d:1400;text-align:center;margin-top:40px">Played <b class="lima">${E.madrugada.n} times</b> between midnight and 5 AM.</div>`));
  }));

  // ─ Estado de ánimo: aura, franjas, meses
  if (E.animo) {
    const A = E.animo, COL = [C.lima, C.cobalto, "#5FD6C0", C.rosa, C.ambar, C.alu], NOM = ["Happy", "Sad", "Relaxed", "Aggressive", "Party", "Danceable"];
    add(dato("aura", "Your emotional aura", 8000, () => { const [a, b] = A.top2;
      return `<div class="lam"><div class="fondo" style="background:radial-gradient(ellipse 90% 60% at 30% 35%,${COL[a]}88,transparent 70%),radial-gradient(ellipse 90% 60% at 75% 70%,${COL[b]}77,transparent 70%),#0B0C0E"></div><div class="grano"></div>${cab(S, "AURA")}` +
        blk(300, `<div class="t-kicker sube" style="--d:100">Your aura this period</div><div class="t-gran sube" style="--d:300;font-size:140px;margin-top:30px;line-height:.95">${NOM[a]}<br>and ${NOM[b].toLowerCase()}</div>`) +
        blk(1560, `<div class="mono gris sube" style="--d:1200;font-size:24px;letter-spacing:.08em">Audio analysis on ${Math.round(A.cobertura * 100)}% of your plays.</div>`) + "</div>";
    }));
    add(dato("animoDia", "Your mood through the day", 8000, () => { const F = ["After midnight", "Morning", "Afternoon", "Night"];
      return lam(S, "AUDIO DAY", fondoBase(50, 50, C.cobalto, 0.14), titulo("From dawn<br>to night") + blk(760, F.map((f, i) => { const m = A.franjas[i]; if (!m) return ""; const k = m.indexOf(Math.max(...m));
        return `<div class="sube" style="--d:${500 + i * 300};display:flex;align-items:center;gap:26px;margin-bottom:46px"><div class="mono gris" style="font-size:30px;width:220px">${f}</div><div class="t-gran" style="font-size:78px;color:${COL[k]}">${NOM[k]}</div></div>`; }).join("")));
    }));
    if (A.mesFeliz && A.mesTriste) add(dato("mesAnimo", "Happiest and saddest month", 8000, () => { const mm = (o) => `${MESES[(o.k % 100) - 1]} ${Math.floor(o.k / 100)}`;
      const caja = (t, o, col, d) => `<div class="sube" style="--d:${d};margin-bottom:60px"><div class="t-kicker" style="color:${col}">${t}</div><div class="t-gran" style="font-size:110px;margin-top:16px">${esc(mm(o))}</div><div class="t-cuerpo gris" style="margin-top:10px">Its signature song: <b style="color:#E8E6E1">${esc(dosLineas(pista(o.p)[1], 30))}</b></div></div>`;
      return lam(S, "CONTRAST", fondoBase(50, 50, C.rosa, 0.14), titulo("Light and shade") + blk(700, caja("THE HAPPIEST", A.mesFeliz, C.lima, 500) + caja("THE MOST MELANCHOLIC", A.mesTriste, C.cobalto, 1300)));
    }));
  }

  // ─ Fases del periodo
  if (E.fases && E.fases.length >= 3) add(dato("fases", "Your phases", 9000, () => lam(S, "PHASES", fondoBase(50, 50, C.ambar, 0.14), titulo("The phases<br>of the period") +
    blk(700, E.fases.map((f, i) => `<div class="sube" style="--d:${400 + i * 380};display:grid;grid-template-columns:70px 1fr;gap:26px;margin-bottom:34px"><div class="t-cond" style="font-size:90px;color:${PAL[i % 4]}">${i + 1}</div><div style="min-width:0"><div class="mono gris" style="font-size:24px">${esc(fechaCorta(f.ini))} → ${esc(fechaCorta(f.fin))}</div><div class="t-gran" style="font-size:58px;line-height:1.05;margin-top:8px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(art(f.a))}</div><div class="mono" style="font-size:24px;color:#cfcdc7;margin-top:6px">${esc(dosLineas(pista(f.p)[1], 40))}</div></div></div>`).join("")))));

  // ─ Recuerdos (solo si existe data/fotos.json)
  const fotos = D.recuerdos || {};
  const dias = Object.keys(fotos).map((k) => ({ k, dia: Date.parse(k) / 86400000, n: S.dias.get(Date.parse(k) / 86400000) || 0 })).filter((x) => x.n > 0).sort((a, b) => b.n - a.n).slice(0, 3);
  dias.forEach((x, j) => add(dato("recuerdo" + (j + 1), "Memory " + (j + 1), 8000, () => {
    const cnt = new Map(); for (let i = S.i0; i < S.i1; i++) if (D.dia[i] === x.dia) cnt.set(D.p[i], (cnt.get(D.p[i]) || 0) + 1);
    const [pid, c] = [...cnt.entries()].sort((a, b) => b[1] - a[1])[0]; const f = fotos[x.k], p = pista(pid);
    return lam(S, j === 0 ? "YOUR MOST PLAYED DAY" : "MEMORY", fondoBase(50, 55, C.ambar, 0.16), blk(230, `<div class="t-kicker sube" style="--d:100">${esc(diaTxt(x.dia))}</div>`) +
      `<div class="zoom" style="--d:300;position:absolute;left:100px;right:100px;top:330px;height:1020px;border-radius:36px;background:#16181D url('${f.img}') center/cover;box-shadow:0 30px 90px #000a,0 0 0 2px #ffffff22"></div>` +
      blk(1400, `<div class="mono ambar sube" style="--d:900;font-size:28px;letter-spacing:.06em">${num(x.n)} plays that day${f.lugar ? " · " + esc(f.lugar) : ""}</div><div class="t-gran sube" style="--d:1100;font-size:62px;line-height:1.05;margin-top:16px">${esc(dosLineas(p[1], 40))}</div><div class="t-cuerpo gris sube" style="--d:1300;margin-top:10px">${esc(art(p[0]))} · ${c}× that day</div>`));
  })));

  // ─ El gran regreso
  if (E.regresos?.length) add(dato("regreso", "The big comeback", 7500, () => { const r = E.regresos[0], y = Math.floor(r.gap / 31557600), m = Math.round((r.gap % 31557600) / 2629800);
    return lam(S, "COMEBACK", fondoBase(50, 45, C.rosa, 0.18), titulo("The big<br>comeback") + blk(740, `<div style="display:flex;justify-content:center" class="zoom"><div>${retrato(D, art(r.a), 360)}</div></div><div class="t-gran sube" style="--d:800;font-size:84px;text-align:center;margin-top:40px">${esc(dosLineas(art(r.a), 24))}</div>
      <div class="t-cuerpo sube" style="--d:1100;text-align:center;margin-top:26px">After <b class="rosa">${y ? y + (y === 1 ? " year" : " years") : ""}${y && m ? " and " : ""}${m ? m + (m === 1 ? " month" : " months") : ""}</b> of silence,<br>it returned with <b>${num(r.n)}</b> plays.</div>`));
  }));

  // ─ Álbum refugio
  if (E.albumRefugio) add(dato("album", "Your refuge album", 7500, () => { const al = D.albums[E.albumRefugio.al];
    return lam(S, "REFUGE ALBUM", fondoBase(50, 40, C.lima, 0.12), titulo("Your refuge<br>album") +
      `<svg class="zoom" style="--d:400;position:absolute;left:290px;top:700px" width="500" height="500" viewBox="0 0 100 100"><rect x="4" y="4" width="92" height="92" rx="6" fill="#16181D" stroke="#ffffff22"/><circle cx="50" cy="50" r="30" fill="none" stroke="${C.ambar}" stroke-width="1.6" stroke-dasharray="40 150" style="transform-origin:50px 50px;animation:gira 12s linear infinite"/><circle cx="50" cy="50" r="18" fill="none" stroke="${C.lima}" stroke-width="1.6" stroke-dasharray="30 90" style="transform-origin:50px 50px;animation:giraI 9s linear infinite"/><circle cx="50" cy="50" r="3" fill="${C.alu}"/></svg>` +
      blk(1290, `<div class="t-gran sube" style="--d:800;font-size:76px;line-height:1.02;text-align:center">${esc(dosLineas(al[1], 34))}</div><div class="t-cuerpo gris sube" style="--d:1000;text-align:center;margin-top:14px">${esc(art(al[0]))}</div><div class="t-cuerpo sube" style="--d:1300;text-align:center;margin-top:34px"><b class="lima">${num(E.albumRefugio.n)}</b> plays across <b>${E.albumRefugio.canciones}</b> different songs.</div>`));
  }));

  // ─ Flechazo / fugaz / un solo tema del disco
  const flech = [E.amorPrimera && ["LOVE AT FIRST LISTEN", C.rosa, pista(E.amorPrimera.p), `You played it <b>${E.amorPrimera.n} times</b> in its first week.`],
    E.fugaz && ["BRIEF BUT INTENSE", C.cobalto, pista(E.fugaz.p), `${Math.round(E.fugaz.pct * 100)}% of its plays were in ${MESES[(E.fugaz.mes % 12)]}, and then it nearly vanished.`],
    E.albumUno && ["JUST ONE TRACK", C.ambar, pista(E.albumUno.p), `From the album “${esc(D.albums[E.albumUno.al][1])}” you only play this one: ${E.albumUno.n} times. Up for the full album?`]].filter(Boolean);
  if (flech.length) add(dato("flechazo", "Crushes and flings", 9000, () => lam(S, "CURIOSITIES", fondoBase(50, 50, C.rosa, 0.14), titulo("Passing<br>loves") +
    blk(700, flech.slice(0, 3).map(([k, col, p, t], i) => `<div class="sube" style="--d:${400 + i * 450};margin-bottom:46px"><div class="t-kicker" style="color:${col}">${k}</div><div class="t-gran" style="font-size:64px;line-height:1.05;margin-top:14px">${esc(dosLineas(p[1], 34))}</div><div class="mono gris" style="font-size:26px;margin-top:8px">${esc(art(p[0]))}</div><div class="t-cuerpo" style="font-size:36px;margin-top:12px">${t}</div></div>`).join("")))));

  // ─ Carrera de artistas
  if (E.carrera && E.carrera.etiquetas.length >= 3) add(dato("carrera", "Artist race", 9000, () => {
    const c = E.carrera, W = 936, H = 700, n = c.etiquetas.length, mx = Math.max(1, ...c.series.flat()), X = (i) => (i / (n - 1)) * W, Y = (v) => H - (v / mx) * H;
    const lineas = c.series.map((s, k) => `<polyline class="trazo" pathLength="1" fill="none" stroke="${PAL[k % 4]}${k > 3 ? "88" : ""}" stroke-width="${k === 0 ? 9 : 5}" stroke-linecap="round" stroke-linejoin="round" points="${s.map((v, i) => `${X(i).toFixed(1)},${Y(v).toFixed(1)}`).join(" ")}" style="animation-duration:2.2s;animation-delay:${500 + k * 350}ms"/>`).join("");
    const ejeX = c.etiquetas.map((e, i) => (e && (n < 16 || i % Math.ceil(n / 12) === 0) ? `<text x="${X(i)}" y="${H + 46}" text-anchor="middle" font-family="Maple Mono" font-size="22" fill="#8C8F96">${e}</text>` : "")).join("");
    return lam(S, "RACE", fondoBase(50, 55, C.cobalto, 0.14), titulo("The race<br>of your artists") +
      `<svg style="position:absolute;left:72px;top:700px" width="${W}" height="${H + 70}" viewBox="0 -20 ${W} ${H + 90}" overflow="visible">${lineas}${ejeX}</svg>` +
      blk(1560, c.artistas.map((a, k) => `<span class="entra" style="--d:${1500 + k * 120};display:inline-flex;align-items:center;gap:10px;margin:0 22px 14px 0;font:600 26px var(--mono)"><i style="width:22px;height:8px;border-radius:4px;background:${PAL[k % 4]}${k > 3 ? "88" : ""};display:inline-block"></i>${esc(dosLineas(art(a), 18))}</span>`).join("")));
  }));

  // ─ Lealtad (año tras año)
  if (E.aniosN >= 3 && E.inmortales.length) add(dato("lealtad", "Loyalty year after year", 9000, () => {
    const ys = E.anios, cw = Math.min(54, Math.floor(560 / ys.length)), x0 = 340;
    return lam(S, "LOYALTY", fondoBase(50, 50, C.lima, 0.10), titulo("The ones<br>who never left") +
      `<svg style="position:absolute;left:72px;top:640px" width="936" height="${E.inmortales.length * 120 + 80}" viewBox="0 0 936 ${E.inmortales.length * 120 + 80}">${E.inmortales.map((r, i) => `<text x="0" y="${i * 120 + 66}" font-family="Mona Sans" font-weight="700" font-size="34" fill="#E8E6E1">${esc(dosLineas(art(r.a), 17))}</text>` + ys.map((y, j) => { const on = r.anios.includes(y); return `<rect class="zoom" style="--d:${400 + i * 120 + j * 40};transform-origin:${x0 + j * cw + cw / 2}px ${i * 120 + 50}px" x="${x0 + j * cw + 3}" y="${i * 120 + 30}" width="${cw - 6}" height="40" rx="10" fill="${on ? C.lima : "#ffffff"}" fill-opacity="${on ? 0.9 : 0.07}"/>`; }).join("")).join("")}${ys.map((y, j) => (ys.length < 14 || j % 2 === 0 ? `<text x="${x0 + j * cw + cw / 2}" y="${E.inmortales.length * 120 + 40}" text-anchor="middle" font-family="Maple Mono" font-size="20" fill="#8C8F96">’${String(y).slice(2)}</text>` : "")).join("")}</svg>` +
      blk(1620, `<div class="t-cuerpo sube" style="--d:1800;text-align:center">${esc(art(E.inmortales[0].a))} plays in <b class="lima">${E.inmortales[0].anios.length} of ${ys.length}</b> years.</div>`));
  }));

  // ─ Calendario de maratones por artista
  if (E.maratonArt?.length) add(dato("maratonArt", "Marathons by artist", 8500, () => { const mx = E.maratonArt[0].n;
    return lam(S, "MARATHONS", fondoBase(50, 50, C.rosa, 0.14), titulo("Your marathon<br>days") + blk(700, E.maratonArt.map((r, i) => `<div class="sube" style="--d:${400 + i * 300};margin-bottom:40px"><div style="display:flex;justify-content:space-between;align-items:baseline;gap:20px"><div class="t-gran" style="font-size:52px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(art(r.a))}</div><div class="mono lima" style="font-size:30px;white-space:nowrap">${r.n} in one day</div></div><div class="mono gris" style="font-size:24px;margin:6px 0 12px">${esc(fdy(r.dia))}</div><div style="height:18px;border-radius:9px;background:#ffffff12;overflow:hidden"><div class="barra-x" style="--d:${600 + i * 300};--w:${r.n / mx};height:100%;width:100%;background:${PAL[i % 4]};border-radius:9px"></div></div></div>`).join("")));
  }));

  // ─ Sesión más larga
  if (E.sesion && E.sesion.n >= 8) add(dato("sesion", "In one go", 7500, () => lam(S, "IN ONE GO", fondoBase(50, 50, C.ambar, 0.18), titulo("In<br>one go") +
    blk(740, `<div class="t-cond lima sube" style="--d:400;font-size:230px;line-height:1">${hhmm(E.sesion.span)}</div><div class="t-cuerpo sube" style="--d:800;margin-top:30px"><b>${num(E.sesion.n)}</b> songs in a row, with no breaks longer than 30 minutes.</div><div class="mono ambar sube" style="--d:1100;font-size:30px;margin-top:26px">${esc(diaTxt(Math.floor((E.sesion.ini - 6 * 3600) / 86400)))}</div>`))));

  // ─ Un día como hoy
  if (E.hoy && E.hoy.anios.length >= 2) add(dato("hoy", "On this day", 8000, () => lam(S, "ON THIS DAY", fondoBase(50, 50, C.cobalto, 0.16), titulo(`On ${MESES[E.hoy.M - 1]} ${E.hoy.D}…`) +
    blk(700, E.hoy.anios.slice(-6).map((r, i) => `<div class="sube" style="--d:${400 + i * 260};display:grid;grid-template-columns:150px 1fr;gap:24px;align-items:baseline;border-bottom:1px solid #ffffff14;padding:20px 0"><div class="t-cond" style="font-size:80px;color:${PAL[i % 4]}">${r.y}</div><div style="min-width:0"><div style="font-weight:700;font-size:42px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(pista(r.p)[1])}</div><div class="mono gris" style="font-size:24px">${esc(art(pista(r.p)[0]))}</div></div></div>`).join("")))));

  // ─ Personalidad
  if (E.personalidad) add(dato("personalidad", "Your personality", 8000, () => lam(S, "PERSONALITY", fondoBase(50, 42, C.ambar, 0.2), blk(290, `<div class="t-kicker sube" style="--d:100">Your listening personality</div><div class="t-gran sube" style="--d:300;font-size:120px;margin-top:24px;line-height:.95">${esc(E.personalidad.nombre)}</div>`) +
    blk(900, E.personalidad.ejes.map(([k, v], i) => `<div class="sube" style="--d:${800 + i * 300};display:flex;justify-content:space-between;align-items:baseline;border-bottom:1px solid #ffffff1f;padding:26px 0"><span class="mono gris" style="font-size:32px;letter-spacing:.1em">${k.toUpperCase()}</span><span class="t-gran" style="font-size:66px;color:${PAL[i]}">${v}</span></div>`).join("") + `<div class="t-cuerpo sube" style="--d:1800;margin-top:44px;text-align:center">${esc(E.personalidad.frase)}</div>`))));

  // ─ Ticket de súper (Receiptify propio)
  add(dato("ticket", "Your receipt", 9000, () => {
    const filas = S.topPistas.slice(0, 10), total = filas.reduce((s, p) => s + p.n, 0), codigo = Array.from({ length: 46 }, (_, i) => 3 + ((hash(S.etiqueta + i) % 5) | 0) * 2);
    let x = 0; const barras = codigo.map((w) => { const r = `<rect x="${x}" y="0" width="${w}" height="110" fill="#0B0C0E"/>`; x += w + 4; return r; }).join("");
    return `<div class="lam">${fondoBase(50, 50, C.gris, 0.10)}${cab(S, "RECEIPT")}
      <div class="sube" style="--d:200;position:absolute;left:150px;right:150px;top:250px;background:#EFEDE6;color:#0B0C0E;padding:60px 56px 66px;font-family:var(--mono);transform:rotate(-1.5deg);box-shadow:0 40px 100px #000a;clip-path:polygon(0 0,100% 0,100% calc(100% - 22px),96% 100%,92% calc(100% - 22px),88% 100%,84% calc(100% - 22px),80% 100%,76% calc(100% - 22px),72% 100%,68% calc(100% - 22px),64% 100%,60% calc(100% - 22px),56% 100%,52% calc(100% - 22px),48% 100%,44% calc(100% - 22px),40% 100%,36% calc(100% - 22px),32% 100%,28% calc(100% - 22px),24% 100%,20% calc(100% - 22px),16% 100%,12% calc(100% - 22px),8% 100%,4% calc(100% - 22px),0 100%)">
        <div style="text-align:center;font-weight:600;font-size:38px;letter-spacing:.14em">WRAPPED</div><div style="text-align:center;font-size:24px;margin-top:6px">YOUR LISTENING ARCHIVE</div>
        <div style="border-top:3px dashed #0B0C0E;margin:26px 0 22px"></div><div style="font-size:24px;display:flex;justify-content:space-between"><span>RECEIPT</span><span>${esc(S.etiqueta)}</span></div>
        <div style="border-top:3px dashed #0B0C0E;margin:22px 0 18px"></div>
        ${filas.map((p) => { const pi = pista(p.id), d = pi[3] > 0 ? `${Math.floor(pi[3] / 60)}:${String(pi[3] % 60).padStart(2, "0")}` : "—"; return `<div style="display:grid;grid-template-columns:64px 1fr auto;gap:12px;font-size:25px;line-height:1.7"><span>${p.n}×</span><span style="overflow:hidden;white-space:nowrap;text-overflow:ellipsis">${esc(pi[1].toUpperCase())}</span><span>${d}</span></div>`; }).join("")}
        <div style="border-top:3px dashed #0B0C0E;margin:22px 0 14px"></div>
        <div style="display:flex;justify-content:space-between;font-weight:600;font-size:32px"><span>TOP 10 TOTAL</span><span>${num(total)} PLAYS</span></div>
        <div style="text-align:center;font-size:22px;margin:26px 0 18px">THANKS FOR LISTENING</div>
        <svg width="100%" height="110" viewBox="0 0 ${x} 110" preserveAspectRatio="none">${barras}</svg></div></div>`;
  }));

  // ─ Cartel de festival
  if (E.topArt18?.length >= 9) add(dato("festival", "Your festival", 9000, () => { const T = E.topArt18, N = (i) => esc(dosLineas(art(T[i].a), 22)), A = String(S.per.anio || S.per.modo === "todo" ? (S.per.anio || "26") : new Date(D.meta.hasta * 1000).getFullYear()).slice(-4);
    return `<div class="lam"><div class="fondo" style="background:linear-gradient(160deg,#3D7EFF55,transparent 45%),linear-gradient(20deg,#E83E8C66,transparent 55%),#0B0C0E"></div><div class="grano"></div>${cab(S, "FESTIVAL")}
      ${blk(240, `<div class="t-kicker sube" style="--d:100;text-align:center;color:${C.lima}">3 days · 1 stage · your place</div><div class="t-gran sube" style="--d:250;font-size:130px;text-align:center;margin-top:22px;line-height:.95">YOUR FEST<br><span class="ambar">${A}</span></div>`)}
      ${blk(780, [0, 1, 2].map((i) => `<div class="sube" style="--d:${600 + i * 350};text-align:center;margin-bottom:22px"><div class="mono gris" style="font-size:22px;letter-spacing:.3em">${["FRIDAY", "SATURDAY", "SUNDAY"][i]}</div><div class="t-cond" style="font-size:${i === 0 ? 132 : 112}px;color:${PAL[i]};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${N(i).toUpperCase()}</div></div>`).join(""))}
      ${blk(1350, `<div class="entra" style="--d:1800;text-align:center;font:700 40px var(--sans);line-height:1.5;color:#E8E6E1">${T.slice(3, 9).map((r) => esc(dosLineas(art(r.a), 20)).toUpperCase()).join(" · ")}</div><div class="entra" style="--d:2200;text-align:center;font:500 28px var(--mono);line-height:1.8;color:#8C8F96;margin-top:36px">${T.slice(9, 18).map((r) => esc(dosLineas(art(r.a), 18)).toUpperCase()).join(" · ")}</div>`)}</div>`; }));

  // ─ Roast cariñoso (reglas sobre datos reales)
  add(dato("roast", "Roast mode", 10000, () => {
    const f = [], top1 = S.topArtistas[0], sh = top1.n / S.n;
    if (S.bucle.n >= 10) f.push(`You played “${esc(dosLineas(pista(S.bucle.pista)[1], 30))}” <b>${S.bucle.n} times</b> in a single day. Everything okay at home?`);
    if (S.pNoche >= 0.3) f.push(`<b>${Math.round(S.pNoche * 100)}%</b> of your music plays between 10 PM and 5 AM. Your neighbors say hi.`);
    if (E.madrugada && E.madrugada.n >= 8) f.push(`Your 3 AM anthem is “${esc(dosLineas(pista(E.madrugada.p)[1], 30))}”, <b>${E.madrugada.n} times</b>. That is a habit, not insomnia.`);
    if (sh >= 0.1) f.push(`<b>${esc(art(top1.id))}</b> is <b>${Math.round(sh * 100)}%</b> of your musical life. That is a relationship.`);
    if (S.racha.n >= 45) f.push(`<b>${S.racha.n} days in a row</b> with music. Such discipline… a pity you do not bring it to exercise.`);
    if (E.silencio?.dias >= 20 && E.silencio.dias <= 120) f.push(`You went <b>${E.silencio.dias} days</b> without music. Did the headphones break, or life?`);
    if (E.albumUno) f.push(`From the album “${esc(dosLineas(D.albums[E.albumUno.al][1], 26))}” you only play one song (${E.albumUno.n} times). The rest of the record says hi.`);
    if (S.topPistas[0].n >= 60) f.push(`Your #1 song has <b>${S.topPistas[0].n} plays</b>. You know it by heart. We all do now.`);
    if (!f.length) f.push("Your taste is so balanced I found nothing to tease you about. How boring… or how healthy.");
    return lam(S, "ROAST", fondoBase(50, 45, C.rosa, 0.2), titulo("Friendly<br>roast", 100, 110) + blk(740, f.slice(0, 4).map((t, i) => `<div class="sube" style="--d:${500 + i * 700};font-size:44px;line-height:1.3;margin-bottom:40px;padding-left:34px;border-left:8px solid ${PAL[i % 4]}">${t}</div>`).join("")) +
      blk(1640, `<div class="mono gris entra" style="--d:3600;font-size:22px">With love. Rule-based on your real data, nothing made up.</div>`));
  }));

  // ─ Cuestionarios interactivos
  add(quizTop(S, D, { art, pista }));
  add(quizHabitos(S, D, { art }));
  return L;
}

/* ═════════════════ cuestionarios ═════════════════ */
function mezclar(arr, semilla) { const r = rng(hash(semilla)), a = [...arr]; for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(r() * (i + 1)); [a[i], a[j]] = [a[j], a[i]]; } return a; }

function quiz(S, { id, nombre, kicker, titulo, preguntas, cierre }) {
  return { id, nombre, dur: 120000, interactiva: true,
    html: () => `<div class="lam">${fondoBase(50, 45, C.ambar, 0.18)}${cab(S, kicker)}<div id="qz" style="position:absolute;left:72px;right:72px;top:250px;bottom:150px"></div></div>`,
    despues: (el) => {
      const q = el.querySelector("#qz"); let i = 0, ok = 0, resp = null;
      const pintar = () => {
        if (i >= preguntas.length) { const pct = Math.round((ok / preguntas.length) * 100); q.innerHTML = cierre(ok, preguntas.length, pct); return; }
        const p = preguntas[i];
        q.innerHTML = `<div class="mono gris" style="font-size:26px;letter-spacing:.14em">${esc(titulo)} · ${i + 1}/${preguntas.length}</div><div class="t-gran sube" style="--d:0;font-size:76px;margin:26px 0 44px;line-height:1.02">${esc(p.q)}</div>` +
          p.o.map((t, k) => `<button class="opc ${resp === null ? "" : k === p.c ? "ok" : k === resp ? "mal" : "off"}" data-o="${k}" ${resp !== null ? "disabled" : ""}>${esc(t)}</button>`).join("") +
          (resp !== null ? `<div class="t-cuerpo sube" style="--d:0;font-size:36px;margin:8px 0 28px">${resp === p.c ? "✔ " : "✘ "}${p.dato}</div><button class="btn-sig" data-n>${i === preguntas.length - 1 ? "See result" : "Next"}</button>` : "");
      };
      q.addEventListener("click", (e) => {
        const o = e.target.closest("[data-o]"), n = e.target.closest("[data-n]"), s = e.target.closest("[data-sig]");
        if (o && resp === null) { resp = +o.dataset.o; if (resp === preguntas[i].c) ok++; pintar(); }
        else if (n) { i++; resp = null; pintar(); }
        else if (s) dispatchEvent(new Event("r-sig"));
      });
      pintar();
    } };
}

function quizTop(S, D, { art, pista }) {
  const t = S.topPistas.slice(0, 4); if (t.length < 4) return null;
  const orden = mezclar(t.map((x, i) => i), "top" + S.etiqueta), c = orden.indexOf(0), tp = pista(t[0].id);
  let primera = null; for (let i = S.i0; i < S.i1; i++) if (D.p[i] === t[0].id) { primera = D.t[i]; break; }
  return quiz(S, { id: "quizTop", nombre: "Quiz: which was your #1?", kicker: "QUIZ", titulo: "TOP SONG QUIZ",
    preguntas: [{ q: "Which was your #1 song this period?", o: orden.map((i) => `${dosLineas(pista(t[i].id)[1], 26)} — ${dosLineas(art(pista(t[i].id)[0]), 16)}`), c,
      dato: `“${esc(dosLineas(tp[1], 30))}” played <b>${num(t[0].n)}</b> times${primera ? ", the first on " + esc(fechaCorta(primera)) : ""}.` }],
    cierre: () => `<div class="t-kicker">Your #1 of the period</div><div class="t-gran lima" style="font-size:100px;margin-top:30px;line-height:1">${esc(dosLineas(tp[1], 30))}</div><div class="t-cuerpo gris" style="margin-top:20px">${esc(art(tp[0]))}</div><div class="t-cond ambar" style="font-size:240px;margin-top:40px">${num(t[0].n)}×</div><button class="btn-sig" data-sig style="margin-top:50px">Continue</button>` });
}

function quizHabitos(S, D, { art }) {
  const num4 = (v) => { const base = [0.45, 0.7, 1.5, 2.2].map((m) => Math.max(1, Math.round(v * m))); const s = new Set([v]); for (const b of base) if (s.size < 4 && !s.has(b)) s.add(b); let k = 1; while (s.size < 4) s.add(v + k++); return [...s]; };
  const opc = (correcta, lista, sem) => { const o = mezclar(lista, sem); return { o, c: o.indexOf(correcta) }; };
  const hs = [...new Set([S.horaPico, (S.horaPico + 5) % 24, (S.horaPico + 11) % 24, (S.horaPico + 17) % 24])];
  const rep = (S.semana.indexOf(Math.max(...S.semana))), dd = [...new Set([rep, (rep + 2) % 7, (rep + 4) % 7, (rep + 5) % 7])];
  const q1 = opc(S.horaPico, hs, "h" + S.etiqueta), q2 = opc(rep, dd, "d" + S.etiqueta), q3 = opc(S.artistasN, num4(S.artistasN), "a" + S.etiqueta), q4 = opc(S.racha.n, num4(S.racha.n), "r" + S.etiqueta);
  return quiz(S, { id: "quizHabitos", nombre: "Quiz: how well do you know yourself?", kicker: "QUIZ", titulo: "HOW WELL DO YOU KNOW YOURSELF?",
    preguntas: [
      { q: "At what hour do you listen to the most music?", o: q1.o.map(horaTxt), c: q1.c, dato: `Your peak hour: <b>${horaTxt(S.horaPico)}</b> (${num(S.hist[S.horaPico])} plays).` },
      { q: "Which is your most musical weekday?", o: q2.o.map((d) => DSEM[d]), c: q2.c, dato: `<b>${DSEM[rep]}</b>, with ${num(S.semana[rep])} plays.` },
      { q: "How many different artists did you listen to?", o: q3.o.map(num), c: q3.c, dato: `It was <b>${num(S.artistasN)}</b> different artists.` },
      { q: "What was your longest streak, in days in a row?", o: q4.o.map((x) => `${x} days`), c: q4.c, dato: `Your streak: <b>${S.racha.n} days</b> in a row.` }],
    cierre: (ok, n, pct) => `<div class="t-kicker">Result</div><div class="t-cond ${pct >= 75 ? "lima" : pct >= 50 ? "ambar" : "rosa"}" style="font-size:330px;margin-top:20px;line-height:1">${ok}/${n}</div><div class="t-gran" style="font-size:86px;line-height:1">${pct >= 75 ? "You know yourself by heart" : pct >= 50 ? "You know yourself fairly well" : "Your ears keep secrets"}</div><div class="t-cuerpo gris" style="margin-top:26px">You know <b>${pct}%</b> of your own habits.</div><button class="btn-sig" data-sig style="margin-top:50px">Continue</button>` });
}
