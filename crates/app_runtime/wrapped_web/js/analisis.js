// Wrapped — extra analysis para las láminas de la investigación (puntos 4 y 5). Todo determinista, solo con campos reales.
import { lower } from "./datos.js";
const DIA = 86400;
const snorm = (t) => (t || "").toLowerCase().normalize("NFKD").replace(/[̀-ͯ]/g, "").replace(/[^a-z0-9]+/g, " ").trim();
export { snorm };

/** Precálculos globales (una sola vez por carga de datos). */
export function preparar(D) {
  const n = D.t.length, na = D.artistas.length, np = D.pistas.length;
  D.prevA = new Int32Array(n).fill(-1); D.primP = new Int32Array(np).fill(-1);
  const ult = new Int32Array(na).fill(-1);
  for (let i = 0; i < n; i++) { const p = D.p[i], a = D.pistas[p][0]; D.prevA[i] = ult[a]; ult[a] = i; if (D.primP[p] < 0) D.primP[p] = i; }
  D.pAlb = new Int32Array(np).fill(-1); D.albums = []; const idx = new Map();
  for (let p = 0; p < np; p++) {
    const al = D.pistas[p][2]; if (!al) continue; const k = D.pistas[p][0] + "|" + snorm(al);
    let id = idx.get(k); if (id === undefined) { id = D.albums.length; idx.set(k, id); D.albums.push([D.pistas[p][0], al]); } D.pAlb[p] = id;
  }
  D.cacheFotos = null;
}

const top = (m, k, f = (x) => x) => [...m.entries()].sort((a, b) => f(b[1]) - f(a[1])).slice(0, k);

export function analizar(D, S) {
  const E = {}; const { i0, i1, n } = S; if (!n) return E;
  const T = D.t, P = D.p, A = (p) => D.pistas[p][0], per = S.per;
  const artAnios = new Map(), artCli = new Map(), artDia = new Map(), albM = new Map(), pNew = new Map(), pMes = new Map(), dm = new Map(), aN = new Map(), firstInP = new Map(), pN = new Map();
  let nuevoN = 0, ss = i0, best = { n: 0, span: -1, ini: T[i0] };
  const cerrar = (fin) => { const span = T[fin] - T[ss]; if (span > best.span) best = { n: fin - ss + 1, span, ini: T[ss] }; };
  for (let i = i0; i < i1; i++) {
    const p = P[i], a = A(p), t = T[i];
    aN.set(a, (aN.get(a) || 0) + 1); pN.set(p, (pN.get(p) || 0) + 1);
    let s = artAnios.get(a); if (!s) artAnios.set(a, (s = new Set())); s.add(D.y[i]);
    let c = artCli.get(a); if (!c) artCli.set(a, (c = new Map())); c.set(D.c[i], (c.get(D.c[i]) || 0) + 1);
    const kd = a * 100000 + D.dia[i]; artDia.set(kd, (artDia.get(kd) || 0) + 1);
    const al = D.pAlb[p]; if (al >= 0) { let o = albM.get(al); if (!o) albM.set(al, (o = { n: 0, s: new Set() })); o.n++; o.s.add(p); }
    if (D.h[i] < 5) dm.set(p, (dm.get(p) || 0) + 1);
    const f = D.primP[p]; if (f >= i0 && t <= T[f] + 7 * DIA) pNew.set(p, (pNew.get(p) || 0) + 1);
    if (D.primera[a] >= i0) nuevoN++;
    if (!firstInP.has(a)) firstInP.set(a, i);
    const km = p * 1000 + (D.y[i] - 2000) * 12 + D.mo[i] - 1; pMes.set(km, (pMes.get(km) || 0) + 1);
    if (i > i0 && t - T[i - 1] > 1800) { cerrar(i - 1); ss = i; }
  }
  cerrar(i1 - 1);
  E.sesion = best; E.pctNuevo = nuevoN / n;
  // primera y última
  E.primera = { p: P[i0], t: T[i0] }; E.ultima = { p: P[i1 - 1], t: T[i1 - 1] };
  // diversidad
  E.albumesN = albM.size; E.promPista = n / S.pistasN;
  // periodo previo
  if (per.modo !== "todo") {
    const t0 = T[i0], t1 = T[i1 - 1], dur = Math.max(DIA, S.rangoFin - S.rangoIni), ini = S.rangoIni - dur - 1, fin = S.rangoIni - 1;
    const j0 = lower(T, ini), j1 = lower(T, fin + 1); const arts = new Set(); for (let j = j0; j < j1; j++) arts.add(A(P[j]));
    E.previo = { n: j1 - j0, artistas: arts.size }; void t0; void t1;
  }
  // silencio más largo
  const ds = [...S.dias.keys()].sort((a, b) => a - b); let sil = { dias: 0 };
  for (let k = 1; k < ds.length; k++) { const g = ds[k] - ds[k - 1] - 1; if (g > sil.dias) sil = { dias: g, desde: ds[k - 1] + 1, hasta: ds[k] - 1 }; }
  E.silencio = sil;
  // dispositivos: por año y exclusividad
  const porAnio = new Map(); for (let i = i0; i < i1; i++) { let m = porAnio.get(D.y[i]); if (!m) porAnio.set(D.y[i], (m = new Map())); m.set(D.c[i], (m.get(D.c[i]) || 0) + 1); }
  E.cliPorAnio = [...porAnio.entries()].sort((a, b) => a[0] - b[0]);
  let ex = null; for (const [a, m] of artCli) { const tot = aN.get(a); if (tot < 20 || m.size < 1) continue; const [c, k] = top(m, 1)[0]; if (D.clientes.length > 1 && k / tot >= 0.9 && (!ex || tot > ex.n)) ex = { a, c, n: tot, pct: k / tot }; }
  E.exclusivo = ex;
  // madrugada
  const mad = top(dm, 1)[0]; E.madrugada = mad ? { p: mad[0], n: mad[1], total: [...dm.values()].reduce((x, y) => x + y, 0) } : null;
  // álbum refugio y álbum de una sola canción
  let ref = null, uno = null;
  for (const [al, o] of albM) { if (o.s.size >= 4 && (!ref || o.n > ref.n)) ref = { al, n: o.n, canciones: o.s.size }; if (o.s.size === 1 && o.n >= 25 && (!uno || o.n > uno.n)) uno = { al, n: o.n, p: [...o.s][0] }; }
  E.albumRefugio = ref; E.albumUno = uno;
  // gran regreso
  let rg = []; for (const [a, f] of firstInP) { if (aN.get(a) < 15) continue; const pr = D.prevA[f]; if (pr < 0) continue; const gap = T[f] - T[pr]; if (gap >= 365 * DIA) rg.push({ a, gap, n: aN.get(a) }); }
  E.regresos = rg.sort((x, y) => y.gap - x.gap).slice(0, 3);
  // amor a primera escucha y fugaz pero intensa
  const an = top(pNew, 1)[0]; E.amorPrimera = an && an[1] >= 5 ? { p: an[0], n: an[1] } : null;
  let fu = null; const tot = new Map(), mx = new Map();
  for (const [k, c] of pMes) { const p = Math.floor(k / 1000), m = k % 1000; tot.set(p, (tot.get(p) || 0) + c); if (c > (mx.get(p)?.c || 0)) mx.set(p, { c, m }); }
  for (const [p, t] of tot) { if (t < 20) continue; const r = mx.get(p).c / t; if (r >= 0.8 && (!fu || t > fu.n)) fu = { p, n: t, pct: r, mes: mx.get(p).m }; }
  E.fugaz = fu;
  // inmortales (lealtad año tras año)
  const ys = new Set(); for (let i = i0; i < i1; i++) ys.add(D.y[i]); E.aniosN = ys.size; E.anios = [...ys].sort((a, b) => a - b);
  E.inmortales = [...artAnios.entries()].map(([a, s]) => ({ a, anios: [...s].sort((x, y) => x - y), n: aN.get(a) })).sort((x, y) => y.anios.length - x.anios.length || y.n - x.n).slice(0, 6);
  // calendario de maratones por artista (mejor día de los 8 artistas principales)
  const topA = top(aN, 8).map(([a]) => a), setA = new Set(topA); const bd = new Map();
  for (const [k, c] of artDia) { const a = Math.floor(k / 100000); if (!setA.has(a)) continue; if (c > (bd.get(a)?.n || 0)) bd.set(a, { n: c, dia: k % 100000 }); }
  E.maratonArt = topA.map((a) => ({ a, ...bd.get(a) })).filter((x) => x.n).sort((x, y) => y.n - x.n).slice(0, 5);
  // carrera de artistas
  const top5 = top(aN, 5).map(([a]) => a), span = (T[i1 - 1] - T[i0]) / DIA;
  const gran = span > 1000 ? "año" : span > 150 ? "mes" : "semana";
  const buck = (i) => (gran === "año" ? D.y[i] : gran === "mes" ? D.y[i] * 12 + D.mo[i] - 1 : Math.floor(D.dia[i] / 7));
  const bs = new Map(); for (let i = i0; i < i1; i++) { const a = A(P[i]); const k = top5.indexOf(a); const b = buck(i); let o = bs.get(b); if (!o) bs.set(b, (o = [0, 0, 0, 0, 0])); if (k >= 0) o[k]++; }
  const bk = [...bs.keys()].sort((a, b) => a - b);
  const lab = (b) => (gran === "año" ? String(b) : gran === "mes" ? ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][b % 12] : "");
  E.carrera = { gran, artistas: top5, etiquetas: bk.map(lab), series: top5.map((a, k) => bk.map((b) => bs.get(b)[k])) };
  // fases (4 bloques de tiempo)
  const t0 = T[i0], tl = Math.max(1, T[i1 - 1] - t0), fases = [0, 1, 2, 3].map(() => ({ a: new Map(), p: new Map(), n: 0, ini: Infinity, fin: 0 }));
  for (let i = i0; i < i1; i++) { const k = Math.min(3, Math.floor(((T[i] - t0) / tl) * 4)), f = fases[k]; const p = P[i], a = A(p); f.a.set(a, (f.a.get(a) || 0) + 1); f.p.set(p, (f.p.get(p) || 0) + 1); f.n++; f.ini = Math.min(f.ini, T[i]); f.fin = Math.max(f.fin, T[i]); }
  E.fases = fases.filter((f) => f.n).map((f) => ({ a: top(f.a, 1)[0][0], p: top(f.p, 1)[0][0], n: f.n, ini: f.ini, fin: f.fin }));
  // estado de ánimo (si existe en los datos)
  if (D.tieneAnimo) {
    const N = ["happy", "sad", "relaxed", "aggressive", "party", "danceable"], franja = (h) => (h < 6 ? 0 : h < 12 ? 1 : h < 18 ? 2 : 3);
    const fr = [0, 1, 2, 3].map(() => ({ s: [0, 0, 0, 0, 0, 0], w: 0 })), mes = new Map(); const ac = [0, 0, 0, 0, 0, 0]; let w = 0;
    for (let i = i0; i < i1; i++) { const m = D.pistas[P[i]][4]; if (!m) continue; w++; const f = fr[franja(D.h[i])], km = D.y[i] * 100 + D.mo[i]; let o = mes.get(km); if (!o) mes.set(km, (o = { s: [0, 0, 0, 0, 0, 0], w: 0, c: new Map() })); for (let k = 0; k < 6; k++) { f.s[k] += m[k]; o.s[k] += m[k]; ac[k] += m[k]; } f.w++; o.w++; o.c.set(P[i], (o.c.get(P[i]) || 0) + 1); }
    if (w) {
      const prom = (o) => o.s.map((x) => x / o.w), por = ac.map((x) => x / w);
      const meses = [...mes.entries()].filter(([, o]) => o.w >= 15).map(([k, o]) => ({ k, m: prom(o), p: top(o.c, 1)[0][0] }));
      E.animo = { nombres: N, por, cobertura: w / n, franjas: fr.map((f) => (f.w ? prom(f) : null)), top2: por.map((v, i) => [v, i]).sort((a, b) => b[0] - a[0]).slice(0, 2).map((x) => x[1]),
        mesFeliz: meses.length > 1 ? meses.reduce((a, b) => (b.m[0] > a.m[0] ? b : a)) : null, mesTriste: meses.length > 1 ? meses.reduce((a, b) => (b.m[1] > a.m[1] ? b : a)) : null };
    }
  }
  // roast, ticket, festival
  E.topArt18 = top(aN, 18).map(([a, c]) => ({ a, n: c }));
  E.top10Share = top(pN, 10).reduce((s, [, c]) => s + c, 0) / n;
  // personalidad (3 ejes siempre; 4.º si hay ánimo)
  const ejes = { explora: E.pctNuevo >= 0.20, noche: S.pNoche >= 0.25, obsesivo: E.top10Share >= 0.10 };
  E.ejes = ejes;
  E.personalidad = personalidad(ejes, E.animo);
  // sesión + hoy
  const hoy = new Date(); const M = hoy.getMonth() + 1, Dd = hoy.getDate(); const porAnioHoy = new Map();
  for (let i = i0; i < i1; i++) if (D.mo[i] === M && D.d[i] === Dd) { let m = porAnioHoy.get(D.y[i]); if (!m) porAnioHoy.set(D.y[i], (m = new Map())); m.set(P[i], (m.get(P[i]) || 0) + 1); }
  E.hoy = { M, D: Dd, anios: [...porAnioHoy.entries()].sort((a, b) => a[0] - b[0]).map(([y, m]) => ({ y, p: top(m, 1)[0][0], n: top(m, 1)[0][1] })) };
  return E;
}

function personalidad(e, an) {
  const A = e.explora ? ["Explorer", "Chases the new"] : ["Loyal", "Keeper of classics"], B = e.noche ? ["Night-owl", "after midnight"] : ["Daytime", "in full daylight"], C = e.obsesivo ? ["Obsessive", "repeats to the bone"] : ["Varied", "never tied down"];
  const nombre = `${A[0]} ${B[0]} ${C[0]}`.replace("Explorer Night-owl Varied", "Night Radar").replace("Loyal Daytime Obsessive", "Loop Heart");
  return { nombre: `The ${nombre}`, frase: `${A[1]}, ${B[1]}, ${C[1]}.`, ejes: [["Exploration", e.explora ? "Explores" : "Loyal"], ["Schedule", e.noche ? "Night" : "Day"], ["Obsession", e.obsesivo ? "High" : "Low"]] };
}
