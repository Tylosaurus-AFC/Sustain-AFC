// Wrapped — láminas (SVG + CSS, sin imágenes). Cada una devuelve { id, nombre, dur, html, despues?(el) } sobre un lienzo de 1080×1920.
import { MESES, MESES_C, horaTxt, fechaHora, fechaCorta, diaTxt, num, aniosPeriodo } from "./datos.js";
import { nuevas, ORDEN } from "./laminas2.js";

export const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
export const C = { ambar: "#FF6B2B", lima: "#D4FF3F", cobalto: "#3D7EFF", rosa: "#E83E8C", alu: "#E8E6E1", gris: "#8C8F96" };
export const PAL = [C.ambar, C.lima, C.cobalto, C.rosa];

export function hash(s) { let h = 2166136261; for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); } return h >>> 0; }
export function rng(seed) { let a = seed; return () => { a |= 0; a = (a + 0x6D2B79F5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }

/** Emblema generativo único por artista (sin parecido a personas): anillos, arcos y un glifo, sembrado por el nombre. */
export function emblema(nombre, px = 300, anim = true) {
  const r = rng(hash(nombre)), c1 = PAL[Math.floor(r() * 4)]; let c2 = PAL[Math.floor(r() * 4)]; if (c2 === c1) c2 = PAL[(PAL.indexOf(c1) + 1 + Math.floor(r() * 3)) % 4];
  const nAnillos = 3 + Math.floor(r() * 3); let g = "";
  g += `<defs><radialGradient id="g${hash(nombre)}" cx="50%" cy="40%" r="75%"><stop offset="0" stop-color="${c1}" stop-opacity=".30"/><stop offset="1" stop-color="#0B0C0E" stop-opacity="0"/></radialGradient></defs>`;
  g += `<circle cx="100" cy="100" r="98" fill="url(#g${hash(nombre)})" stroke="#ffffff18"/>`;
  for (let i = 0; i < nAnillos; i++) {
    const rad = 28 + i * (62 / nAnillos) + r() * 4, circ = 2 * Math.PI * rad, seg = 0.25 + r() * 0.6;
    const col = i % 2 ? c2 : c1, dir = r() > 0.5 ? "gira" : "giraI", t = 9 + r() * 16;
    g += `<circle cx="100" cy="100" r="${rad.toFixed(1)}" fill="none" stroke="${col}" stroke-width="${(2 + r() * 3).toFixed(1)}" stroke-linecap="round" stroke-dasharray="${(circ * seg).toFixed(1)} ${(circ * (1 - seg)).toFixed(1)}" style="transform-origin:100px 100px;${anim ? `animation:${dir} ${t.toFixed(1)}s linear infinite` : ""}"/>`;
  }
  const lados = [3, 4, 5, 6][Math.floor(r() * 4)], rr = 17 + r() * 8, rot = r() * 60; let pts = "";
  for (let i = 0; i < lados; i++) { const a = ((i / lados) * 360 + rot) * Math.PI / 180; pts += `${(100 + rr * Math.sin(a)).toFixed(1)},${(100 - rr * Math.cos(a)).toFixed(1)} `; }
  g += `<polygon points="${pts}" fill="none" stroke="${C.alu}" stroke-width="1.6" opacity=".9"/>`;
  const ini = (nombre.match(/[A-Za-z0-9À-ɏ]/) || ["•"])[0].toUpperCase();
  g += `<text x="100" y="${107 + 0}" text-anchor="middle" font-family="Maple Mono,monospace" font-weight="600" font-size="22" fill="${C.alu}">${esc(ini)}</text>`;
  return `<svg viewBox="0 0 200 200" width="${px}" height="${px}" style="overflow:visible">${g}</svg>`;
}

export const snorm = (t) => t.toLowerCase().normalize("NFKD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, " ").trim();
/** Foto libre del artista (círculo recortado) si existe; si no, emblema generativo. */
export function retrato(D, nombre, px) {
  const f = D.fotos?.[snorm(nombre)];
  if (!f) return emblema(nombre, px);
  return `<div style="width:${px}px;height:${px}px;border-radius:50%;background:#16181D url('${f.img}') center/cover;box-shadow:0 0 0 ${Math.max(3, px / 60)}px #FF6B2B,0 0 ${px / 4}px #FF6B2B55"></div>`;
}
export const fondoBase = (cx = 50, cy = 38, col = C.ambar, a = 0.20) =>
  `<div class="fondo" style="background:radial-gradient(ellipse 75% 55% at ${cx}% ${cy}%,${col}${Math.round(a * 255).toString(16).padStart(2, "0")},transparent 70%),radial-gradient(ellipse 80% 50% at 50% 110%,#3D7EFF22,transparent 70%),#0B0C0E"></div><div class="grano"></div>`;
export const cab = (S, k = "") => `<div class="cab"><span>WRAPPED</span><span>${esc(S.etiqueta)}</span></div>${k ? `<div class="pie-l"><span>${k}</span><span>YOUR LISTENING ARCHIVE</span></div>` : ""}`;
export const aros = (cx, cy, rs, cols, opa = 0.5) => `<svg class="fondo" viewBox="0 0 1080 1920" style="opacity:${opa}">${rs.map((r, i) => { const circ = 2 * Math.PI * r, seg = 0.18 + (i % 4) * 0.13; return `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${cols[i % cols.length]}" stroke-width="${i % 3 ? 2 : 5}" stroke-linecap="round" stroke-dasharray="${circ * seg} ${circ * (1 - seg)}" style="transform-origin:${cx}px ${cy}px;animation:${i % 2 ? "gira" : "giraI"} ${26 + i * 7}s linear infinite"/>`; }).join("")}</svg>`;
export const contar = (el, sel, hasta, ms = 2200, dec = 0, delay = 500) => {
  const n = el.querySelector(sel); if (!n) return; const t0 = performance.now() + delay;
  const fmt = (v) => v.toLocaleString("en-US", { minimumFractionDigits: dec, maximumFractionDigits: dec });
  n.textContent = fmt(0);
  const paso = (t) => { const k = Math.min(1, Math.max(0, (t - t0) / ms)); n.textContent = fmt(hasta * (1 - Math.pow(1 - k, 4))); if (k < 1 && n.isConnected) requestAnimationFrame(paso); };
  requestAnimationFrame(paso);
};
export const dosLineas = (s, max = 26) => (s.length > max ? s.slice(0, max - 1) + "…" : s);

/* ═════════════════ láminas ═════════════════ */
export function construir(S, D) {
  const L = [];
  const art = (id) => D.artistas[id];
  const pista = (id) => D.pistas[id];
  const top1 = S.topArtistas[0], tp1 = S.topPistas[0];

  // 1 · Portada: un año, o «2025–2026» (más chico) si el periodo abarca varios.
  const [aIni, aFin] = aniosPeriodo(S.per, D), varios = aIni !== aFin;
  L.push({ id: "portada", nombre: "Cover", dur: 6500, html: () => `
    <div class="lam">${fondoBase(50, 45, C.ambar, 0.28)}${aros(540, 900, [180, 250, 330, 420, 520, 640], PAL, 0.65)}
      <div class="cab"><span>YOUR LISTENING ARCHIVE</span><span>${esc(S.etiqueta)}</span></div>
      <div style="position:absolute;left:72px;right:72px;top:690px;text-align:center">
        <div class="t-kicker sube" style="--d:200">${varios ? "Your years in music" : "Your year in music"}</div>
        <div class="t-gran sube" style="--d:380;font-size:150px;margin-top:34px">WRAPPED</div>
        <div class="t-gran ambar sube" style="--d:560;font-size:${varios ? 150 : 300}px;margin-top:${varios ? 40 : 6}px">${varios ? `${aIni}–${aFin}` : aFin}</div>
      </div>
      <div class="pie-l entra" style="--d:1500"><span>TAP TO ADVANCE</span><span>${num(S.n)} PLAYS</span></div></div>` });

  // 2 · Horas
  const dias = S.horas / 24;
  L.push({ id: "horas", nombre: "Total time", dur: 7500, html: () => `
    <div class="lam">${fondoBase(50, 52, C.cobalto, 0.22)}${aros(540, 1010, [260, 360, 470, 590], [C.cobalto, C.ambar], 0.55)}${cab(S, "TIME")}
      <div style="position:absolute;left:72px;right:72px;top:300px">
        <div class="t-gran sube" style="--d:150;font-size:92px">This period<br>you listened for</div></div>
      <div style="position:absolute;left:0;right:0;top:720px;text-align:center">
        <div class="t-gran lima zoom" style="--d:500;font-size:330px" id="cnt">0</div>
        <div class="t-cond ambar sube" style="--d:900;font-size:130px;margin-top:6px">hours</div></div>
      <div style="position:absolute;left:72px;right:72px;bottom:230px;text-align:center">
        <div class="t-cuerpo sube" style="--d:1300">That is <b>${dias >= 1 ? dias.toFixed(1) + " whole days" : Math.round(S.horas * 60) + " minutes"}</b> of non-stop music.</div>
        <div style="display:flex;gap:14px;justify-content:center;margin-top:40px;flex-wrap:wrap">
          <span class="pildora entra" style="--d:1700">${num(S.n)} plays</span><span class="pildora entra" style="--d:1850">${num(S.artistasN)} artists</span><span class="pildora entra" style="--d:2000">${num(S.pistasN)} tracks</span></div>
        ${S.estimado > 0.2 ? `<div class="mono entra gris" style="--d:2400;font-size:22px;margin-top:34px;letter-spacing:.06em">Estimate: ${Math.round(S.estimado * 100)}% of the tracks have no recorded duration yet.</div>` : ""}</div></div>`,
    despues: (el) => contar(el, "#cnt", S.horas, 2400, S.horas < 100 ? 1 : 0, 700) });

  // 3 · Primera canción
  const pri = D.pistas[D.p[S.primera]];
  L.push({ id: "primera", nombre: "First song", dur: 7000, html: () => `
    <div class="lam">${fondoBase(50, 40, C.rosa, 0.2)}${cab(S, "FIRST PLAY")}
      <div style="position:absolute;left:72px;right:72px;top:300px"><div class="t-kicker sube" style="--d:100">Let's start at the beginning</div>
        <div class="t-gran sube" style="--d:300;font-size:96px;margin-top:30px">Your first song<br>of the period</div></div>
      <svg class="zoom" style="--d:600;position:absolute;left:210px;top:760px" width="660" height="660" viewBox="0 0 200 200"><g style="transform-origin:100px 100px;animation:gira 14s linear infinite">
        <circle cx="100" cy="100" r="96" fill="#101216" stroke="#ffffff22"/>${[84, 74, 64, 54, 44, 34].map((r, i) => `<circle cx="100" cy="100" r="${r}" fill="none" stroke="#ffffff${i % 2 ? "0c" : "16"}" stroke-width="1.2"/>`).join("")}
        <circle cx="100" cy="100" r="26" fill="${C.ambar}"/><circle cx="100" cy="100" r="3" fill="#0B0C0E"/><path d="M100 4a96 96 0 0 1 60 22" stroke="${C.lima}" stroke-width="2" fill="none" stroke-linecap="round"/></g></svg>
      <div style="position:absolute;left:72px;right:72px;top:1470px;text-align:center">
        <div class="mono ambar sube" style="--d:1100;font-size:32px;letter-spacing:.06em">${esc(fechaHora(D.t[S.primera]))}</div>
        <div class="t-gran sube" style="--d:1300;font-size:78px;margin-top:22px;line-height:1">${esc(dosLineas(pri[1], 40))}</div>
        <div class="t-cuerpo gris sube" style="--d:1500;margin-top:14px">${esc(art(pri[0]))}</div></div></div>` });

  // 4 · Hora pico (reloj de 24 h)
  const mxH = Math.max(...S.hist), cx = 540, cy = 1010;
  L.push({ id: "hora", nombre: "Your hour", dur: 7500, html: () => {
    let lin = "", num24 = "";
    for (let h = 0; h < 24; h++) {
      const a = (h / 24) * 2 * Math.PI, c = S.hist[h] / mxH, r0 = 210, r1 = 210 + 60 + c * 280, pico = h === S.horaPico;
      lin += `<line class="trazo" pathLength="1" x1="${cx + r0 * Math.sin(a)}" y1="${cy - r0 * Math.cos(a)}" x2="${cx + r1 * Math.sin(a)}" y2="${cy - r1 * Math.cos(a)}" stroke="${pico ? C.lima : C.ambar}" stroke-opacity="${pico ? 1 : 0.35 + c * 0.6}" stroke-width="${pico ? 22 : 16}" stroke-linecap="round" style="animation-delay:${400 + h * 45}ms"/>`;
    }
    for (const h of [0, 6, 12, 18]) { const a = (h / 24) * 2 * Math.PI, r = 160; num24 += `<text x="${cx + r * Math.sin(a)}" y="${cy - r * Math.cos(a) + 10}" text-anchor="middle" font-family="Maple Mono" font-size="28" fill="#8C8F96">${h === 0 ? "12a" : h === 12 ? "12p" : h % 12 + (h < 12 ? "a" : "p")}</text>`; }
    return `<div class="lam">${fondoBase(50, 48, C.ambar, 0.18)}${cab(S, "PEAK HOUR")}
      <div style="position:absolute;left:72px;right:72px;top:300px"><div class="t-kicker sube" style="--d:100">Your music came alive around</div>
        <div class="t-gran lima sube" style="--d:300;font-size:190px;margin-top:24px">${esc(horaTxt(S.horaPico))}</div></div>
      <svg style="position:absolute;left:0;top:0" width="1080" height="1920" viewBox="0 0 1080 1920"><circle cx="${cx}" cy="${cy}" r="190" fill="none" stroke="#ffffff18" stroke-width="2"/>${lin}${num24}
        <circle cx="${cx}" cy="${cy}" r="8" fill="${C.alu}"/></svg>
      <div style="position:absolute;left:72px;right:72px;bottom:210px;text-align:center"><div class="t-cuerpo sube" style="--d:1700">${S.pNoche >= 0.25 ? `<b class="ambar">${Math.round(S.pNoche * 100)}%</b> of your plays happened between 10 PM and 5 AM.` : `Your most musical weekday: <b class="ambar">${["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"][S.diaSemana]}</b>.`}</div></div></div>`; } });

  // 5 · Calendario de calor
  L.push({ id: "calor", nombre: "Heat map", dur: 8000, html: () => `
    <div class="lam">${fondoBase(50, 30, C.lima, 0.10)}${cab(S, "HEAT MAP")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-gran sube" style="--d:100;font-size:96px">Every day<br>your music played</div>
        <div class="mono gris sube" style="--d:300;font-size:26px;margin-top:22px;letter-spacing:.06em">${num(S.diasConMusica)} days with music · brighter = more plays</div></div>
      ${heatmap(S, D)}</div>` });

  // 6 · Día maratón + bucle
  const bp = pista(S.bucle.pista);
  L.push({ id: "maraton", nombre: "Marathon and loop", dur: 8000, html: () => `
    <div class="lam">${fondoBase(50, 55, C.rosa, 0.18)}${cab(S, "RECORDS")}
      <div style="position:absolute;left:72px;right:72px;top:290px">
        <div class="t-kicker sube" style="--d:100">Your most musical day</div>
        <div class="t-cond lima sube" style="--d:300;font-size:260px;margin-top:20px" id="cnt">0</div>
        <div class="t-cuerpo sube" style="--d:600;margin-top:4px">plays in a single day.</div>
        <div class="mono ambar sube" style="--d:800;font-size:30px;margin-top:18px;letter-spacing:.04em">${esc(diaTxt(S.maraton.dia))}</div></div>
      ${S.bucle.n >= 3 ? `<div style="position:absolute;left:72px;right:72px;top:1130px;padding-top:50px;border-top:2px solid #ffffff20">
        <div class="t-kicker sube" style="--d:1200">Loop mode</div>
        <div class="t-gran sube" style="--d:1350;font-size:84px;margin-top:22px;line-height:1">${esc(dosLineas(bp[1], 34))}</div>
        <div class="t-cuerpo gris sube" style="--d:1500;margin-top:10px">${esc(art(bp[0]))}</div>
        <div class="t-cuerpo sube" style="--d:1700;margin-top:34px">You played it <b class="rosa">${S.bucle.n} times</b> on ${esc(diaTxt(S.bucle.dia).replace(/^[^,]+, /, ""))}.</div></div>` : ""}</div>`,
    despues: (el) => contar(el, "#cnt", S.maraton.n, 1800, 0, 500) });

  // 7 · Top 5 canciones
  L.push({ id: "canciones", nombre: "Top songs", dur: 9000, html: () => `
    <div class="lam">${fondoBase(50, 20, C.ambar, 0.16)}${cab(S, "TOP SONGS")}
      <div style="position:absolute;left:72px;right:72px;top:270px"><div class="t-gran sube" style="--d:80;font-size:100px">Your top 5 songs</div></div>
      <div style="position:absolute;left:72px;right:72px;top:470px">${S.topPistas.slice(0, 5).map((p, i) => { const pi = pista(p.id), k = 4 - i; return `<div class="fila sube ${i === 0 ? "uno" : ""}" style="--d:${500 + k * 650}"><div class="n">${i + 1}</div><div><div class="nom">${esc(dosLineas(pi[1], 44))}</div><div class="sub">${esc(art(pi[0]))}</div></div><div class="cant">${num(p.n)}×</div></div>`; }).join("")}</div></div>` });

  // 8 · Top 5 artistas con emblemas
  L.push({ id: "artistas", nombre: "Top artists", dur: 9500, html: () => {
    const [a1, ...resto] = S.topArtistas.slice(0, 5);
    return `<div class="lam">${fondoBase(50, 28, C.cobalto, 0.2)}${cab(S, "TOP ARTISTS")}
      <div style="position:absolute;left:72px;right:72px;top:270px"><div class="t-kicker sube" style="--d:80">Who kept you company most</div></div>
      <div class="zoom" style="--d:2500;position:absolute;left:0;right:0;top:360px;text-align:center;display:flex;justify-content:center">${retrato(D, art(a1.id), 440)}</div>
      <div style="position:absolute;left:72px;right:72px;top:830px;text-align:center" class="sube" id="a1" ><div style="animation:sube 1s var(--ease) 2800ms both;opacity:0"><div class="t-gran lima" style="font-size:92px;line-height:1">${esc(dosLineas(art(a1.id), 22))}</div>
        <div class="mono" style="font-size:30px;margin-top:20px;color:#cfcdc7;letter-spacing:.06em">${num(a1.n)} plays · ${num(a1.seg / 3600 < 1 ? a1.seg / 60 : a1.seg / 3600)} ${a1.seg / 3600 < 1 ? "min" : "h"}</div></div></div>
      <div style="position:absolute;left:72px;right:72px;top:1130px;display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:26px 30px">
        ${resto.map((a, i) => `<div class="sube" style="--d:${1900 - i * 450};display:flex;align-items:center;gap:22px;padding:20px;border-radius:26px;background:#ffffff0a;border:1px solid #ffffff14"><div style="flex:none">${retrato(D, art(a.id), 120)}</div><div style="min-width:0;flex:1"><div class="mono ambar" style="font-size:24px">#${i + 2}</div><div style="font-weight:700;font-size:38px;line-height:1.05;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(art(a.id))}</div><div class="mono gris" style="font-size:22px;margin-top:6px">${num(a.n)} plays</div></div></div>`).join("")}</div></div>`; } });

  // 9 · Racha
  if (S.racha.n >= 2) L.push({ id: "racha", nombre: "Streak", dur: 6500, html: () => {
    const n = Math.min(S.racha.n, 60); let pts = "";
    for (let i = 0; i < n; i++) { const col = i % 10, fila = Math.floor(i / 10); pts += `<circle class="zoom" style="--d:${500 + i * 38};transform-origin:${90 + col * 100}px ${fila * 100 + 40}px" cx="${90 + col * 100}" cy="${fila * 100 + 40}" r="30" fill="${i === n - 1 ? C.lima : C.ambar}" fill-opacity="${i === n - 1 ? 1 : 0.35 + (i / n) * 0.6}"/>`; }
    return `<div class="lam">${fondoBase(50, 48, C.ambar, 0.2)}${cab(S, "STREAK")}
      <div style="position:absolute;left:72px;right:72px;top:300px"><div class="t-kicker sube" style="--d:100">Your longest streak</div>
        <div class="t-cond lima sube" style="--d:300;font-size:330px;margin-top:20px" id="cnt">0</div>
        <div class="t-gran sube" style="--d:600;font-size:96px">days in a row</div></div>
      <svg style="position:absolute;left:0;top:1030px" width="1080" height="${Math.ceil(n / 10) * 100 + 60}" viewBox="0 0 1080 ${Math.ceil(n / 10) * 100 + 60}">${pts}</svg>
      <div style="position:absolute;left:72px;right:72px;bottom:210px"><div class="t-cuerpo sube" style="--d:2600;text-align:center">It ended on <b class="ambar">${esc(diaTxt(S.racha.fin).replace(/^[^,]+, /, ""))}</b>.</div></div></div>`; },
    despues: (el) => contar(el, "#cnt", S.racha.n, 1700, 0, 500) });

  // 10 · Ánimo (solo con datos de audio)
  if (S.animo) {
    const nombres = [["Happy", C.lima], ["Sad", C.cobalto], ["Relaxed", "#5FD6C0"], ["Aggressive", C.rosa], ["Party", C.ambar], ["Danceable", C.alu]];
    const orden = S.animo.m.map((v, i) => [v, i]).sort((a, b) => b[0] - a[0]);
    L.push({ id: "animo", nombre: "Your mood", dur: 8500, html: () => `
      <div class="lam">${fondoBase(50, 40, nombres[orden[0][1]][1], 0.22)}${cab(S, "MOOD")}
        <div style="position:absolute;left:72px;right:72px;top:300px"><div class="t-kicker sube" style="--d:100">What was playing at home</div>
          <div class="t-gran sube" style="--d:300;font-size:120px;margin-top:24px">Mood<br><span style="color:${nombres[orden[0][1]][1]}">${nombres[orden[0][1]][0]}</span></div></div>
        <div style="position:absolute;left:72px;right:72px;top:860px">${nombres.map(([n, col], i) => `<div class="sube" style="--d:${700 + i * 160};margin-bottom:46px"><div style="display:flex;justify-content:space-between;font:600 34px var(--mono);margin-bottom:14px"><span>${n}</span><span style="color:${col}">${Math.round(S.animo.m[i] * 100)} %</span></div><div style="height:26px;border-radius:13px;background:#ffffff12;overflow:hidden"><div class="barra-x" style="--d:${900 + i * 160};--w:${Math.max(0.02, S.animo.m[i])};height:100%;width:100%;background:${col};border-radius:13px"></div></div></div>`).join("")}</div>
        <div class="pie-l" style="bottom:150px;font-size:20px"><span>AUDIO ANALYSIS · ${Math.round(S.animo.cobertura * 100)}% OF YOUR PLAYS</span><span></span></div></div>` });
  }

  // 11 · Línea de tiempo de años
  const ys = [...S.anios.keys()].sort((a, b) => a - b);
  if (ys.length > 1) L.push({ id: "tiempo", nombre: "Timeline", dur: 8000, html: () => {
    const mx = Math.max(...S.anios.values()), ancho = 936 / ys.length, mxy = ys.find((y) => S.anios.get(y) === mx);
    return `<div class="lam">${fondoBase(50, 50, C.cobalto, 0.16)}${cab(S, "YEAR BY YEAR")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-gran sube" style="--d:100;font-size:96px">${ys.length} years<br>of music</div>
        <div class="t-cuerpo sube" style="--d:400;margin-top:26px">Your most intense year: <b class="lima">${mxy}</b> with ${num(mx)} plays.</div></div>
      <svg style="position:absolute;left:72px;top:850px" width="936" height="880" viewBox="0 0 936 880">${ys.map((y, i) => { const h = Math.max(6, (S.anios.get(y) / mx) * 640), x = i * ancho + ancho * 0.14, w = ancho * 0.72;
        return `<g><rect class="crece" x="${x}" y="${700 - h}" width="${w}" height="${h}" rx="${Math.min(12, w / 2)}" fill="${y === mxy ? C.lima : C.ambar}" fill-opacity="${y === mxy ? 1 : 0.55}" style="animation-delay:${500 + i * 120}ms"/><text x="${x + w / 2}" y="760" text-anchor="middle" font-family="Maple Mono" font-size="${ys.length > 12 ? 24 : 28}" fill="#8C8F96">’${String(y).slice(2)}</text></g>`; }).join("")}</svg></div>`; } });

  // 12 · Eterno / Fantasma
  if (S.eterno && S.eterno.anios >= 3 || S.fantasmas.length) L.push({ id: "vinculos", nombre: "Eternal and ghost", dur: 8500, html: () => {
    const fa = S.fantasmas[0], gap = fa ? (D.t[D.regreso.get(fa.id)] - D.t[D.regreso.get(fa.id) - 1]) : 0;
    const bloque = (tit, id, ln1, ln2, d, col) => `<div class="sube" style="--d:${d};display:flex;gap:34px;align-items:center;padding:34px;border-radius:34px;background:#ffffff0a;border:1px solid #ffffff14"><div style="flex:none">${retrato(D, art(id), 220)}</div><div style="min-width:0"><div class="t-kicker" style="color:${col}">${tit}</div><div style="font-weight:800;font-size:58px;line-height:1.05;margin-top:12px;letter-spacing:-.01em">${esc(dosLineas(art(id), 22))}</div><div class="mono" style="font-size:25px;color:#cfcdc7;margin-top:12px;line-height:1.45">${ln1}<br>${ln2}</div></div></div>`;
    return `<div class="lam">${fondoBase(50, 55, C.rosa, 0.16)}${cab(S, "BONDS")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-gran sube" style="--d:100;font-size:96px">The ones<br>who never leave</div></div>
      <div style="position:absolute;left:72px;right:72px;top:760px;display:flex;flex-direction:column;gap:40px">
        ${S.eterno && S.eterno.anios >= 3 ? bloque("THE ETERNAL", S.eterno.id, `Played across ${S.eterno.anios} different years`, `${num(S.eterno.n)} plays in total`, 500, C.lima) : ""}
        ${fa ? bloque("THE GHOST", fa.id, `Vanished for ${Math.round(gap / 31557600)} years`, `and came back: ${num(fa.n)} plays`, 1300, C.rosa) : ""}</div></div>`; } });

  // 13 · Descubrimientos (solo si el periodo no es todo el historial)
  if (S.per.modo !== "todo" && S.nuevos.length >= 3) L.push({ id: "nuevos", nombre: "Discoveries", dur: 7500, html: () => `
    <div class="lam">${fondoBase(50, 42, C.lima, 0.14)}${cab(S, "DISCOVERIES")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-kicker sube" style="--d:100">People you did not know</div>
        <div class="t-cond lima sube" style="--d:300;font-size:300px;margin-top:20px" id="cnt">0</div>
        <div class="t-gran sube" style="--d:600;font-size:92px">new artists</div></div>
      <div style="position:absolute;left:72px;right:72px;top:1130px">${S.nuevos.slice(0, 5).map((a, i) => `<div class="fila sube" style="--d:${1000 + i * 260};grid-template-columns:1fr auto;padding:22px 0"><div class="nom" style="font-size:46px">${esc(dosLineas(art(a.id), 30))}</div><div class="cant" style="font-size:30px">${num(a.n)}×</div></div>`).join("")}</div></div>`,
    despues: (el) => contar(el, "#cnt", S.nuevos.length, 1700, 0, 500) });

  // 14 · Dispositivos (solo si hay más de un origen relevante)
  const nombreCli = { lastfm: "Last.fm history", "multi-scrobbler": "YouTube Music bot", Laptop: "Computer", iPod: "iPod", "": "Other" };
  if (S.clientes.length > 1 && S.clientes[0].n / S.n < 0.95) L.push({ id: "dispositivos", nombre: "Devices", dur: 7500, html: () => {
    const mx = S.clientes[0].n;
    return `<div class="lam">${fondoBase(50, 45, C.cobalto, 0.18)}${cab(S, "DEVICES")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-gran sube" style="--d:100;font-size:96px">Where did<br>it play?</div></div>
      <div style="position:absolute;left:72px;right:72px;top:820px">${S.clientes.slice(0, 5).map((c, i) => `<div class="sube" style="--d:${500 + i * 260};margin-bottom:54px"><div style="display:flex;justify-content:space-between;font:600 34px var(--mono);margin-bottom:14px"><span>${esc(nombreCli[c.nombre] ?? c.nombre)}</span><span class="lima">${num(c.n)}</span></div><div style="height:28px;border-radius:14px;background:#ffffff12;overflow:hidden"><div class="barra-x" style="--d:${700 + i * 260};--w:${c.n / mx};height:100%;width:100%;background:${PAL[i % 4]};border-radius:14px"></div></div></div>`).join("")}</div></div>`; } });

  // 15 · Arquetipo
  L.push({ id: "arquetipo", nombre: "Your archetype", dur: 7500, html: () => `
    <div class="lam">${fondoBase(50, 42, C.ambar, 0.24)}${cab(S, "ARCHETYPE")}
      <div style="position:absolute;left:72px;right:72px;top:290px;text-align:center"><div class="t-kicker sube" style="--d:100">Your rhythm this period</div>
        <div class="t-gran sube" style="--d:300;font-size:132px;margin-top:26px;line-height:.95">${esc(S.arquetipo.nombre)}</div></div>
      <div class="zoom" style="--d:700;position:absolute;left:0;right:0;top:720px;display:flex;justify-content:center;animation-name:zoom,flota;animation-duration:1.2s,6s;animation-iteration-count:1,infinite;animation-delay:700ms,2s">${objetoArquetipo(S.arquetipo.id)}</div>
      <div style="position:absolute;left:72px;right:72px;bottom:230px;text-align:center"><div class="t-cuerpo sube" style="--d:1500">${esc(S.arquetipo.razon)}</div></div></div>` });

  // 16 · Cierre / tarjeta compartible
  L.push({ id: "cierre", nombre: "Final card", dur: 12000, html: () => `
    <div class="lam">${fondoBase(50, 38, C.ambar, 0.26)}${aros(540, 780, [330, 450, 580], PAL, 0.4)}
      <div class="cab"><span>WRAPPED</span><span>${esc(S.etiqueta)}</span></div>
      <div style="position:absolute;left:72px;right:72px;top:250px;text-align:center"><div class="t-kicker sube" style="--d:100">Your listening archive</div>
        <div class="t-gran sube" style="--d:250;font-size:104px;margin-top:22px">Your summary</div></div>
      <div style="position:absolute;left:72px;right:72px;top:620px;display:grid;grid-template-columns:1fr 1fr;gap:26px">
        ${[["TIME", `${num(S.horas)} h`, C.lima], ["PLAYS", num(S.n), C.ambar], ["ARTIST #1", dosLineas(art(top1.id), 18), C.alu], ["SONG #1", dosLineas(pista(tp1.id)[1], 18), C.alu], ["PEAK HOUR", horaTxt(S.horaPico), C.cobalto], ["STREAK", `${S.racha.n} days`, C.rosa]].map(([k, v, col], i) =>
          `<div class="sube" style="--d:${500 + i * 160};padding:30px 32px;border-radius:28px;background:#ffffff0b;border:1px solid #ffffff16;min-width:0"><div class="mono gris" style="font-size:22px;letter-spacing:.14em">${k}</div><div style="font-weight:800;font-size:${String(v).length > 12 ? 40 : 58}px;line-height:1.05;margin-top:14px;color:${col};overflow:hidden;text-overflow:ellipsis;white-space:nowrap;letter-spacing:-.01em">${esc(v)}</div></div>`).join("")}</div>
      <div class="zoom" style="--d:1600;position:absolute;left:72px;right:72px;top:1300px;text-align:center"><div class="t-gran ambar" style="font-size:96px;line-height:1">${esc(S.arquetipo.nombre)}</div></div>
      <div class="pie-l entra" style="--d:2200;bottom:120px"><span>${num(D.meta.total)} PLAYS IN THE ARCHIVE</span><span>END</span></div></div>` });

  // Créditos de carátulas
  const usados = [...new Set([...S.topArtistas.slice(0, 5).map((a) => a.id), S.eterno?.id, S.fantasmas[0]?.id].filter((x) => x !== undefined && x !== null))]
    .map((id) => [art(id), D.fotos?.[snorm(art(id))]]).filter(([, f]) => f);
  if (usados.length) L.push({ id: "creditos", nombre: "Cover credits", dur: 6000, html: () => `
    <div class="lam">${fondoBase(50, 40, C.gris, 0.10)}${cab(S, "CREDITS")}
      <div style="position:absolute;left:72px;right:72px;top:290px"><div class="t-gran sube" style="--d:100;font-size:84px">Cover art</div>
        <div class="t-cuerpo gris sube" style="--d:300;margin-top:20px;font-size:36px">Covers of the most played albums in your own library.</div></div>
      <div style="position:absolute;left:72px;right:72px;top:720px">${usados.map(([n, f], i) => `<div class="sube" style="--d:${500 + i * 180};padding:22px 0;border-bottom:1px solid #ffffff14"><div style="font-weight:700;font-size:40px">${esc(n)}</div><div class="mono gris" style="font-size:24px;margin-top:8px;line-height:1.4">${esc((f.autor || "unknown author").slice(0, 60))} · ${esc(f.licencia)}</div></div>`).join("")}</div></div>` });

  for (const l of nuevas(S, D, { art, pista })) if (l) L.push(l);
  const pos = (l) => { const k = ORDEN.indexOf(l.id); return k < 0 ? 900 : k; };
  const omitir = new Set(["primera"]);
  return L.filter((l) => !omitir.has(l.id)).map((l, i) => [l, i]).sort((a, b) => pos(a[0]) - pos(b[0]) || a[1] - b[1]).map((x) => x[0]);
}

/* ═════════════════ piezas ═════════════════ */
function heatmap(S, D) {
  const per = S.per;
  const dEpoch = (y, m, d) => Date.UTC(y, m - 1, d) / 86400000;
  let a, b;
  if (per.modo === "anio") { a = dEpoch(per.anio, 1, 1); b = dEpoch(per.anio, 12, 31); }
  else if (per.modo === "mes") { a = dEpoch(per.anio, per.mes, 1); b = dEpoch(per.anio, per.mes + 1, 0); }
  else if (per.modo === "rango") { const [y1, m1, d1] = per.desde.split("-").map(Number), [y2, m2, d2] = per.hasta.split("-").map(Number); a = dEpoch(y1, m1, d1); b = dEpoch(y2, m2, d2); }
  else { a = D.dia[S.i0]; b = D.dia[S.i1 - 1]; }
  const mx = Math.max(...S.dias.values()), nivel = (c) => (c ? 0.18 + 0.82 * Math.sqrt(c / mx) : 0);
  const fa = new Date(a * 86400000), fb = new Date(b * 86400000);
  const nMeses = (fb.getUTCFullYear() - fa.getUTCFullYear()) * 12 + fb.getUTCMonth() - fa.getUTCMonth() + 1;
  if (b - a > 400) {   // cuadrícula años × meses
    const y0 = fa.getUTCFullYear(), y1 = fb.getUTCFullYear(), celda = Math.min(60, Math.floor(790 / 12)), nF = y1 - y0 + 1, alto = Math.min(78, Math.floor(1000 / nF));
    let s = `<svg style="position:absolute;left:72px;top:760px" width="936" height="${nF * alto + 70}" viewBox="0 0 936 ${nF * alto + 70}">`;
    for (let m = 0; m < 12; m++) s += `<text x="${130 + m * 67 + 28}" y="20" text-anchor="middle" font-family="Maple Mono" font-size="20" fill="#8C8F96">${MESES_C[m]}</text>`;
    for (let y = y0; y <= y1; y++) { s += `<text x="0" y="${58 + (y - y0) * alto + alto * 0.35}" font-family="Maple Mono" font-size="${alto < 50 ? 20 : 26}" fill="#8C8F96">${y}</text>`;
      for (let m = 0; m < 12; m++) { const c = S.meses.get(y * 100 + m + 1) || 0; s += `<rect class="zoom" style="--d:${300 + (y - y0) * 40 + m * 25};transform-origin:${130 + m * 67 + 28}px ${58 + (y - y0) * alto + alto * 0.35}px" x="${130 + m * 67}" y="${40 + (y - y0) * alto}" width="58" height="${alto - 8}" rx="8" fill="${C.ambar}" fill-opacity="${c ? 0.15 + 0.85 * Math.sqrt(c / Math.max(...S.meses.values())) : 0.06}"/>`; } }
    return s + "</svg>";
  }
  const grande = nMeses === 1, cel = grande ? 118 : nMeses <= 3 ? 58 : 32, gap = grande ? 14 : nMeses <= 3 ? 8 : 5, cols = grande ? 1 : 3, step = cel + gap;
  const bloqueW = 6 * step, bloqueH = 7 * step + 46, ancho = grande ? 7 * step : cols * bloqueW + (cols - 1) * 40;
  const filas = grande ? 1 : Math.ceil(nMeses / cols);
  let s = `<svg style="position:absolute;left:${(1080 - ancho) / 2}px;top:${grande ? 780 : 800}px" width="${ancho}" height="${filas * (bloqueH + 28)}" viewBox="0 0 ${ancho} ${filas * (bloqueH + 28)}">`;
  let idx = 0, y = fa.getUTCFullYear(), m = fa.getUTCMonth(), maxDia = 0, maxC = 0; for (const [d, c] of S.dias) if (c > maxC) { maxC = c; maxDia = d; }
  for (let k = 0; k < nMeses; k++, m++) {
    if (m > 11) { m = 0; y++; }
    const bx = grande ? 0 : (k % cols) * (bloqueW + 40), by = grande ? 0 : Math.floor(k / cols) * (bloqueH + 28);
    const primero = dEpoch(y, m + 1, 1), dim = new Date(Date.UTC(y, m + 1, 0)).getUTCDate(), dow0 = (new Date(primero * 86400000).getUTCDay() + 6) % 7;
    s += `<text x="${bx}" y="${by + 26}" font-family="Maple Mono" font-size="${grande ? 30 : 22}" font-weight="600" fill="#cfcdc7">${MESES_C[m].toUpperCase()}${nMeses > 12 || fa.getUTCFullYear() !== fb.getUTCFullYear() ? " " + String(y).slice(2) : ""}</text>`;
    for (let d = 1; d <= dim; d++) {
      const de = primero + d - 1, off = dow0 + d - 1, col = Math.floor(off / 7), row = off % 7, c = S.dias.get(de) || 0, fuera = de < a || de > b;
      const x = grande ? row * step : bx + col * step, yy = grande ? by + 46 + col * step : by + 46 + row * step;
      s += `<rect class="zoom" style="--d:${300 + idx * 14};transform-origin:${x + cel / 2}px ${yy + cel / 2}px" x="${x}" y="${yy}" width="${cel}" height="${cel}" rx="${cel > 40 ? 14 : 6}" fill="${de === maxDia ? C.lima : C.ambar}" fill-opacity="${fuera ? 0.02 : c ? nivel(c) : 0.07}"/>`;
      if (grande) s += `<text x="${x + cel / 2}" y="${yy + cel / 2 + 8}" text-anchor="middle" font-family="Maple Mono" font-size="24" fill="${c ? "#0B0C0E" : "#5d6068"}" font-weight="600">${d}</text>`;
      idx++;
    }
  }
  return s + "</svg>";
}

function objetoArquetipo(id) {
  const g = (inner) => `<svg viewBox="0 0 200 200" width="560" height="560" style="overflow:visible">${inner}</svg>`;
  const aro = (r, col, dash, t, dir = "gira") => `<circle cx="100" cy="100" r="${r}" fill="none" stroke="${col}" stroke-width="2.4" stroke-linecap="round" stroke-dasharray="${dash}" style="transform-origin:100px 100px;animation:${dir} ${t}s linear infinite"/>`;
  const base = aro(96, "#ffffff26", "1 0", 1) + aro(80, C.ambar, "120 380", 22) + aro(66, C.cobalto, "80 340", 17, "giraI");
  switch (id) {
    case "nocturno": return g(base + `<path d="M118 52a52 52 0 1 0 30 84 44 44 0 0 1-30-84z" fill="${C.alu}"/><circle cx="140" cy="62" r="4" fill="${C.lima}"/><circle cx="154" cy="90" r="2.6" fill="${C.lima}"/>`);
    case "madrugador": return g(base + `<circle cx="100" cy="112" r="34" fill="${C.ambar}"/><path d="M30 134h140" stroke="${C.alu}" stroke-width="3"/>${[0, 1, 2, 3, 4, 5, 6].map((i) => `<line x1="${100 + 48 * Math.cos(Math.PI * (1 + i / 6))}" y1="${112 + 48 * Math.sin(Math.PI * (1 + i / 6))}" x2="${100 + 64 * Math.cos(Math.PI * (1 + i / 6))}" y2="${112 + 64 * Math.sin(Math.PI * (1 + i / 6))}" stroke="${C.lima}" stroke-width="3" stroke-linecap="round"/>`).join("")}`);
    case "fiel": return g(base + `<path d="M100 140s-42-26-42-58a22 22 0 0 1 42-10 22 22 0 0 1 42 10c0 32-42 58-42 58z" fill="${C.rosa}"/>`);
    case "explorador": return g(base + `<circle cx="100" cy="100" r="40" fill="none" stroke="${C.alu}" stroke-width="3"/><path d="M100 100l16-30-30 16z" fill="${C.lima}"/><path d="M100 100l-16 30 30-16z" fill="${C.ambar}"/>`);
    case "tarde": return g(base + `<circle cx="100" cy="100" r="30" fill="${C.ambar}"/>${Array.from({ length: 12 }, (_, i) => `<line x1="${100 + 42 * Math.cos(i * Math.PI / 6)}" y1="${100 + 42 * Math.sin(i * Math.PI / 6)}" x2="${100 + 56 * Math.cos(i * Math.PI / 6)}" y2="${100 + 56 * Math.sin(i * Math.PI / 6)}" stroke="${C.lima}" stroke-width="3" stroke-linecap="round"/>`).join("")}`);
    default: return g(base + `<circle cx="100" cy="100" r="26" fill="${C.alu}"/><circle cx="100" cy="100" r="10" fill="#0B0C0E"/><path d="M60 100a40 40 0 0 1 80 0" stroke="${C.lima}" stroke-width="4" fill="none" stroke-linecap="round"/>`);
  }
}

export function mensajeVacio(S) {
  return { id: "vacio", nombre: "No data", dur: 60000, html: () => `<div class="lam">${fondoBase(50, 45, C.gris, 0.12)}${cab(S)}
    <div style="position:absolute;left:72px;right:72px;top:760px;text-align:center"><div class="t-gran sube" style="--d:100;font-size:120px">Silence</div>
      <div class="t-cuerpo gris sube" style="--d:400;margin-top:34px">There are no plays in this period.<br>Try another date range.</div></div></div>` };
}
