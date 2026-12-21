// Wrapped — data engine. Todo se calcula en el navegador a partir de data/escuchas.json.
const TZ = undefined; // the viewer's own time zone
const fmt = new Intl.DateTimeFormat("en-GB", { timeZone: TZ, hourCycle: "h23", year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", weekday: "short" });
const DOW = { Mon: 0, Tue: 1, Wed: 2, Thu: 3, Fri: 4, Sat: 5, Sun: 6 };
export const MESES = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
export const MESES_C = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DUR_ESTIMADA = 210; // s; se usa solo para pistas sin duración conocida

export async function cargar(url) {
  const D = await (await fetch(url, { cache: "no-cache" })).json();
  const n = D.t.length;
  D.y = new Uint16Array(n); D.mo = new Uint8Array(n); D.d = new Uint8Array(n); D.h = new Uint8Array(n); D.w = new Uint8Array(n); D.dia = new Int32Array(n);
  const cache = new Map();                       // hora local por «bloque de hora»: evita 44 mil llamadas a Intl
  for (let i = 0; i < n; i++) {
    const blk = Math.floor(D.t[i] / 3600);
    let r = cache.get(blk);
    if (!r) {
      const p = {}; for (const x of fmt.formatToParts(new Date(blk * 3600000))) p[x.type] = x.value;
      r = [+p.year, +p.month, +p.day, +p.hour, DOW[p.weekday], Math.floor(Date.UTC(+p.year, +p.month - 1, +p.day) / 86400000)];
      cache.set(blk, r);
    }
    D.y[i] = r[0]; D.mo[i] = r[1]; D.d[i] = r[2]; D.w[i] = r[4]; D.dia[i] = r[5];
    D.h[i] = r[3];
  }
  // La hora exacta puede cambiar dentro del bloque solo por husos con medias horas; México no los tiene.
  // Primera aparición de cada artista y huecos largos (para «descubrimientos» y «fantasma»)
  const na = D.artistas.length;
  D.primera = new Int32Array(na).fill(-1);
  D.ultima = new Int32Array(na).fill(-1);
  D.regreso = new Map();                        // artista -> índice de escucha en que volvió tras ≥3 años
  const TRES = 3 * 365.25 * 86400;
  for (let i = 0; i < n; i++) {
    const a = D.pistas[D.p[i]][0];
    if (D.primera[a] < 0) D.primera[a] = i;
    else if (D.t[i] - D.t[D.ultima[a]] >= TRES) D.regreso.set(a, i);
    D.ultima[a] = i;
  }
  D.anios = [...new Set(D.y)].sort((a, b) => a - b);
  // duración promedio conocida (para estimar las que faltan)
  let s = 0, c = 0; for (const p of D.pistas) if (p[3] > 0) { s += p[3]; c++; }
  D.durProm = c ? s / c : DUR_ESTIMADA;
  D.tieneAnimo = D.pistas.some((p) => p[4]);
  return D;
}

export function lower(arr, v) { let lo = 0, hi = arr.length; while (lo < hi) { const m = (lo + hi) >> 1; if (arr[m] < v) lo = m + 1; else hi = m; } return lo; }

export function epochLocal(y, m, d, fin = false) {
  // epoch (s) del inicio (o fin) de un día calendario en la zona horaria del navegador
  return (fin ? new Date(y, m - 1, d, 23, 59, 59) : new Date(y, m - 1, d)).getTime() / 1000;
}

export function etiquetaPeriodo(per, D) {
  if (per.modo === "todo") return `${D.anios[0]}–${D.anios[D.anios.length - 1]}`;
  if (per.modo === "anio") return String(per.anio);
  if (per.modo === "mes") return `${MESES[per.mes - 1]} ${per.anio}`;
  const f = (s) => { const [y, m, d] = s.split("-"); return `${MESES_C[+m - 1]} ${+d}, ${y}`; };
  return `${f(per.desde)} – ${f(per.hasta)}`;
}

/** Primer y último año que abarca el periodo (para la portada y el festival). */
export function aniosPeriodo(per, D) {
  if (per.modo === "todo") return [D.anios[0], D.anios[D.anios.length - 1]];
  if (per.modo === "rango") return [+per.desde.slice(0, 4), +per.hasta.slice(0, 4)];
  return [per.anio, per.anio];
}

export function rango(per, D) {
  if (per.modo === "todo") return [0, 4e9];
  if (per.modo === "anio") return [epochLocal(per.anio, 1, 1), epochLocal(per.anio, 12, 31, true)];
  if (per.modo === "mes") { const ult = new Date(Date.UTC(per.anio, per.mes, 0)).getUTCDate(); return [epochLocal(per.anio, per.mes, 1), epochLocal(per.anio, per.mes, ult, true)]; }
  const [y1, m1, d1] = per.desde.split("-").map(Number), [y2, m2, d2] = per.hasta.split("-").map(Number);
  return [epochLocal(y1, m1, d1), epochLocal(y2, m2, d2, true)];
}

export function calcular(D, per) {
  const [t0, t1] = rango(per, D);
  const i0 = lower(D.t, t0), i1 = lower(D.t, t1 + 1);
  const S = { per, etiqueta: etiquetaPeriodo(per, D), i0, i1, n: i1 - i0, D, rangoIni: t0, rangoFin: Math.min(t1, D.meta.hasta + 1) };
  if (S.n === 0) return S;
  const art = new Map(), pis = new Map(), horas = new Array(24).fill(0), sem = new Array(7).fill(0), dias = new Map(), pisDia = new Map(), anios = new Map(), meses = new Map();
  let seg = 0, sinDur = 0;
  for (let i = i0; i < i1; i++) {
    const p = D.p[i], pa = D.pistas[p], a = pa[0];
    const dur = pa[3] > 0 ? pa[3] : (sinDur++, D.durProm);
    seg += dur;
    const A = art.get(a) || { id: a, n: 0, seg: 0, pistas: new Map() }; A.n++; A.seg += dur; A.pistas.set(p, (A.pistas.get(p) || 0) + 1); art.set(a, A);
    const P = pis.get(p) || { id: p, n: 0, seg: 0 }; P.n++; P.seg += dur; pis.set(p, P);
    horas[D.h[i]]++; sem[D.w[i]]++;
    dias.set(D.dia[i], (dias.get(D.dia[i]) || 0) + 1);
    const kd = D.dia[i] * 100000 + p; pisDia.set(kd, (pisDia.get(kd) || 0) + 1);
    anios.set(D.y[i], (anios.get(D.y[i]) || 0) + 1);
    const km = D.y[i] * 100 + D.mo[i]; meses.set(km, (meses.get(km) || 0) + 1);
  }
  S.seg = seg; S.horas = seg / 3600; S.estimado = sinDur / S.n;
  S.artistasN = art.size; S.pistasN = pis.size;
  S.topArtistas = [...art.values()].sort((a, b) => b.n - a.n || b.seg - a.seg).slice(0, 10);
  S.topPistas = [...pis.values()].sort((a, b) => b.n - a.n || b.seg - a.seg).slice(0, 10);
  S.hist = horas; S.semana = sem; S.dias = dias; S.anios = anios; S.meses = meses;
  S.horaPico = horas.indexOf(Math.max(...horas));
  const noche = horas.slice(22).reduce((a, b) => a + b, 0) + horas.slice(0, 5).reduce((a, b) => a + b, 0);
  S.pNoche = noche / S.n; S.pMadrugada = horas.slice(5, 9).reduce((a, b) => a + b, 0) / S.n;
  S.pTarde = horas.slice(12, 19).reduce((a, b) => a + b, 0) / S.n;
  S.diaSemana = sem.indexOf(Math.max(...sem));
  // día maratón y bucle
  let mx = 0, mxd = 0; for (const [d, c] of dias) if (c > mx) { mx = c; mxd = d; } S.maraton = { dia: mxd, n: mx };
  let bm = 0, bk = 0; for (const [k, c] of pisDia) if (c > bm) { bm = c; bk = k; }
  S.bucle = { n: bm, dia: Math.floor(bk / 100000), pista: bk % 100000 };
  // racha de días consecutivos
  const ds = [...dias.keys()].sort((a, b) => a - b); let best = 0, cur = 0, bestFin = 0, prev = null;
  for (const d of ds) { cur = prev !== null && d === prev + 1 ? cur + 1 : 1; if (cur > best) { best = cur; bestFin = d; } prev = d; }
  S.racha = { n: best, fin: bestFin };
  S.diasConMusica = ds.length;
  // primera / última
  S.primera = i0; S.ultima = i1 - 1;
  // descubrimientos (artistas cuya primera escucha de todo el historial cae en el periodo) y regresos (≥3 años de ausencia)
  S.nuevos = []; for (const A of art.values()) { const f = D.primera[A.id]; if (f >= i0 && f < i1) S.nuevos.push(A); }
  S.nuevos.sort((a, b) => b.n - a.n);
  S.fantasmas = []; for (const A of art.values()) { const r = D.regreso.get(A.id); if (r !== undefined && r >= i0 && r < i1) S.fantasmas.push(A); }
  S.fantasmas.sort((a, b) => b.n - a.n);
  // artista «eterno»: más años distintos con escuchas dentro del periodo
  const aniosArt = new Map();
  for (let i = i0; i < i1; i++) { const a = D.pistas[D.p[i]][0]; let s = aniosArt.get(a); if (!s) aniosArt.set(a, (s = new Set())); s.add(D.y[i]); }
  let ea = -1, en = 0; for (const [a, s] of aniosArt) if (s.size > en || (s.size === en && art.get(a).n > (art.get(ea)?.n || 0))) { en = s.size; ea = a; }
  S.eterno = ea >= 0 ? { id: ea, anios: en, n: art.get(ea).n } : null;
  // clientes / dispositivos
  const cli = new Map(); for (let i = i0; i < i1; i++) cli.set(D.c[i], (cli.get(D.c[i]) || 0) + 1);
  S.clientes = [...cli.entries()].map(([c, n]) => ({ nombre: D.clientes[c] || "—", n })).sort((a, b) => b.n - a.n);
  // ánimo (solo si hay datos por pista)
  if (D.tieneAnimo) {
    const acc = [0, 0, 0, 0, 0, 0]; let w = 0;
    for (let i = i0; i < i1; i++) { const m = D.pistas[D.p[i]][4]; if (!m) continue; for (let k = 0; k < 6; k++) acc[k] += m[k]; w++; }
    if (w) S.animo = { m: acc.map((v) => v / w), cobertura: w / S.n };
  }
  S.arquetipo = arquetipo(S);
  return S;
}

function arquetipo(S) {
  const topShare = S.topArtistas[0].n / S.n, variedad = S.artistasN / S.n;
  if (S.pNoche >= 0.30) return { id: "nocturno", nombre: "Loyal Night Owl", razon: `${Math.round(S.pNoche * 100)}% of your plays happen between 10 PM and 5 AM.` };
  if (S.pMadrugada >= 0.22) return { id: "madrugador", nombre: "Early Bird Speaker", razon: `${Math.round(S.pMadrugada * 100)}% of your music plays between 5 and 9 AM.` };
  if (topShare >= 0.12) return { id: "fiel", nombre: "True Heart", razon: `A single artist makes up ${Math.round(topShare * 100)}% of your period.` };
  if (variedad >= 0.22) return { id: "explorador", nombre: "Archive Explorer", razon: `${S.artistasN.toLocaleString("en-US")} different artists in ${S.n.toLocaleString("en-US")} plays.` };
  if (S.pTarde >= 0.42) return { id: "tarde", nombre: "Afternoon Soundtrack", razon: `${Math.round(S.pTarde * 100)}% of your music plays between 12 and 7 PM.` };
  return { id: "equilibrista", nombre: "Sonic Tightrope Walker", razon: "No habit dominates: you spread your music across the day." };
}

// ───────── utilidades de presentación ─────────
export const nombreArtista = (D, id) => D.artistas[id];
export function horaTxt(h) { const s = h < 12 ? "AM" : "PM"; return `${h % 12 || 12} ${s}`; }
export function fechaCorta(ts) { return new Date(ts * 1000).toLocaleDateString("en-US", { timeZone: TZ, day: "numeric", month: "long", year: "numeric" }); }
export function fechaHora(ts) {
  const f = new Date(ts * 1000);
  const d = f.toLocaleDateString("en-US", { timeZone: TZ, month: "long", day: "numeric" });
  const h = f.toLocaleTimeString("en-US", { timeZone: TZ, hour: "numeric", minute: "2-digit", hour12: true });
  return `${d} at ${h}`;
}
export function diaTxt(diaEpoch) { return new Date(diaEpoch * 86400000).toLocaleDateString("en-US", { timeZone: "UTC", weekday: "long", month: "long", day: "numeric", year: "numeric" }); }
export const num = (n) => Math.round(n).toLocaleString("en-US");
