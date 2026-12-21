import { cargar, calcular, MESES, num, etiquetaPeriodo } from "./datos.js";
import { construir, mensajeVacio } from "./laminas.js";
import { preparar, analizar } from "./analisis.js";

const $ = (s) => document.querySelector(s);
const stage = $("#stage"), viewport = $("#viewport"), escena = $("#escena");
let D, S, laminas = [], idx = 0, timer = null, restante = 0, inicio = 0, pausado = false;
let per = { modo: "todo" };

/* ───────── escalado 9:16 ───────── */
function ajustar() {
  const mov = matchMedia("(max-width:820px)").matches, pad = mov ? 0 : 32;
  const W = escena.clientWidth - pad, H = escena.clientHeight - pad;
  let h = H, w = h * 9 / 16; if (w > W) { w = W; h = w * 16 / 9; }
  if (mov) { w = W; h = H; }                       // móvil: pantalla completa; el lienzo se ajusta sin recortar
  viewport.style.width = w + "px"; viewport.style.height = h + "px";
  const k = Math.min(w / 1080, h / 1920);
  stage.style.transform = `translate(${(w - 1080 * k) / 2}px,${(h - 1920 * k) / 2}px) scale(${k})`;
}
addEventListener("resize", ajustar); ajustar();

/* ───────── periodo ───────── */
const selAnio = $("#sel-anio"), selMes = $("#sel-mes"), fd = $("#f-desde"), fh = $("#f-hasta");
function pintarPanel() {
  document.querySelectorAll("#modos .chip").forEach((b) => b.setAttribute("aria-selected", b.dataset.modo === per.modo));
  $("#g-anio").hidden = !(per.modo === "anio" || per.modo === "mes");
  $("#g-mes").hidden = per.modo !== "mes";
  $("#g-rango").hidden = per.modo !== "rango";
  if (per.anio) selAnio.value = per.anio; if (per.mes) selMes.value = per.mes;
  if (per.desde) fd.value = per.desde; if (per.hasta) fh.value = per.hasta;
}
function aHash() {
  const h = per.modo === "todo" ? "" : per.modo === "anio" ? `#${per.anio}` : per.modo === "mes" ? `#${per.anio}-${String(per.mes).padStart(2, "0")}` : `#${per.desde}..${per.hasta}`;
  history.replaceState(null, "", location.pathname + h);
}
function deHash() {
  const h = location.hash.slice(1); let m;
  if ((m = h.match(/^(\d{4})$/))) return { modo: "anio", anio: +m[1] };
  if ((m = h.match(/^(\d{4})-(\d{2})$/))) return { modo: "mes", anio: +m[1], mes: +m[2] };
  if ((m = h.match(/^(\d{4}-\d{2}-\d{2})\.\.(\d{4}-\d{2}-\d{2})$/))) return { modo: "rango", desde: m[1], hasta: m[2] };
  return { modo: "todo" };
}
function cambiarModo(m) {
  const ult = D.anios[D.anios.length - 1], hoy = new Date(D.meta.hasta * 1000);
  if (m === "anio") per = { modo: "anio", anio: per.anio || ult };
  else if (m === "mes") per = { modo: "mes", anio: per.anio || ult, mes: per.mes || (hoy.getUTCMonth() + 1) };
  else if (m === "rango") { const d = (t) => new Date(t * 1000).toISOString().slice(0, 10); per = { modo: "rango", desde: per.desde || d(D.meta.hasta - 90 * 86400), hasta: per.hasta || d(D.meta.hasta) }; }
  else per = { modo: "todo" };
  aplicar();
}
function aplicar() {
  if (per.modo === "rango" && per.desde > per.hasta) [per.desde, per.hasta] = [per.hasta, per.desde];
  pintarPanel(); aHash(); S = calcular(D, per); S.E = analizar(D, S); resumenPanel();
  laminas = S.n ? construir(S, D) : [mensajeVacio(S)];
  pintarIndice(); pintarBarra(); ir(0);
}
function resumenPanel() {
  $("#resumen-p").innerHTML = S.n
    ? `<b>${S.etiqueta}</b><br>${num(S.n)} plays · ${num(S.horas)} h<br>${num(S.artistasN)} artists · ${num(S.pistasN)} tracks`
    : `<b>${S.etiqueta}</b><br>No plays in this period.`;
}
document.querySelectorAll("#modos .chip").forEach((b) => b.addEventListener("click", () => cambiarModo(b.dataset.modo)));
selAnio.addEventListener("change", () => { per.anio = +selAnio.value; aplicar(); });
selMes.addEventListener("change", () => { per.mes = +selMes.value; aplicar(); });
fd.addEventListener("change", () => { if (fd.value) { per.desde = fd.value; aplicar(); } });
fh.addEventListener("change", () => { if (fh.value) { per.hasta = fh.value; aplicar(); } });

/* ───────── reproductor ───────── */
function pintarIndice() {
  $("#indice").innerHTML = laminas.map((l, i) => `<li data-i="${i}"><i>${String(i + 1).padStart(2, "0")}</i>${l.nombre}</li>`).join("");
  $("#indice").querySelectorAll("li").forEach((li) => li.addEventListener("click", () => ir(+li.dataset.i)));
}
function pintarBarra() { $("#barra").innerHTML = laminas.map(() => "<span><b></b></span>").join(""); }
function ir(i) {
  clearTimeout(timer);
  idx = Math.max(0, Math.min(laminas.length - 1, i));
  const l = laminas[idx];
  stage.innerHTML = l.html();
  l.despues?.(stage);
  document.querySelectorAll("#barra span").forEach((s, k) => { s.className = k < idx ? "hecho" : k === idx ? "act" : ""; });
  document.querySelectorAll("#indice li").forEach((li, k) => li.classList.toggle("act", k === idx));
  document.body.classList.toggle("inter", !!l.interactiva);
  restante = l.dur; inicio = performance.now();
  $("#barra").style.setProperty("--dur", l.dur + "ms");
  document.querySelectorAll("#barra span.act b").forEach((b) => { b.style.animation = "none"; void b.offsetWidth; b.style.animation = ""; b.style.animationDuration = l.dur + "ms"; });
  if (!pausado && !l.interactiva) programar();
}
function programar() { clearTimeout(timer); inicio = performance.now(); if (idx < laminas.length - 1) timer = setTimeout(() => ir(idx + 1), restante); }
function pausar(v) {
  if (v === pausado) return; pausado = v; document.body.classList.toggle("pausa", v);
  stage.style.setProperty("--x", 0); stage.classList.toggle("detenido", v);
  stage.querySelectorAll("*").forEach((e) => { e.style.animationPlayState = v ? "paused" : ""; });
  if (v) { clearTimeout(timer); restante -= performance.now() - inicio; } else programar();
  $("#ic-pausa").innerHTML = v ? '<path d="M7 4l13 8-13 8z" fill="currentColor"/>' : '<path d="M8 5v14M16 5v14" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"/>';
}
$("#b-pausa").addEventListener("click", () => pausar(!pausado));
$("#b-periodo").addEventListener("click", () => document.body.classList.add("hoja"));
$("#cerrar-hoja").addEventListener("click", () => document.body.classList.remove("hoja"));
let t0 = 0, mant = false, mt = null;
$("#toques").addEventListener("pointerdown", (e) => { t0 = performance.now(); mant = false; mt = setTimeout(() => { mant = true; pausar(true); }, 220); });
$("#toques").addEventListener("pointerup", (e) => {
  clearTimeout(mt); if (mant) { pausar(false); return; }
  const d = +(e.target.dataset?.ir ?? 0); if (d) ir(idx + d);
});
$("#toques").addEventListener("pointerleave", () => { clearTimeout(mt); if (mant) pausar(false); });
addEventListener("r-sig", () => ir(idx + 1));
addEventListener("keydown", (e) => {
  if (/INPUT|SELECT|TEXTAREA/.test(document.activeElement?.tagName)) return;
  if (e.key === "ArrowRight" || e.key === "PageDown") ir(idx + 1);
  else if (e.key === "ArrowLeft" || e.key === "PageUp") ir(idx - 1);
  else if (e.key === " ") { e.preventDefault(); pausar(!pausado); }
});
// el interior de la lámina no debe interceptar los toques
new MutationObserver(() => {}).observe(stage, { childList: true });

/* ───────── arranque ───────── */
(async () => {
  try { D = await cargar("data/escuchas.json"); }
  catch (e) { stage.innerHTML = `<div class="lam"><div style="padding:300px 72px"><div class="t-gran" style="font-size:90px">No data</div><div class="t-cuerpo gris" style="margin-top:30px">Could not load data/escuchas.json</div></div></div>`; return; }
  try { D.fotos = await (await fetch("data/artistas.json", { cache: "no-cache" })).json(); for (const k in D.fotos) if (!D.fotos[k]) delete D.fotos[k]; } catch { D.fotos = {}; }
  selAnio.innerHTML = D.anios.map((a) => `<option value="${a}">${a}</option>`).join("");
  selMes.innerHTML = MESES.map((m, i) => `<option value="${i + 1}">${m[0].toUpperCase() + m.slice(1)}</option>`).join("");
  const m = D.meta;
  $("#meta-datos").innerHTML = `${num(m.total)} plays<br>${num(m.artistas)} artists<br>${num(m.pistas)} tracks<br>${new Date(m.desde * 1000).getFullYear()} – ${new Date(m.hasta * 1000).getFullYear()}<br>Durations: ${num(m.con_duracion)}/${num(m.pistas)}<br>Mood: ${num(m.con_animo)}/${num(m.pistas)}`;
  preparar(D);
  try { D.recuerdos = await (await fetch("data/fotos.json", { cache: "no-cache" })).json(); } catch { D.recuerdos = {}; }
  per = deHash(); aplicar();
  addEventListener("hashchange", () => { per = deHash(); aplicar(); });
})();
