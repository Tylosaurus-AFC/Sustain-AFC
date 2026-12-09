//! Sustain300e: prototipo opt-in de Genius v3 (no altera el comportamiento por omisión de v2).
//!
//! Reúne las mejoras validadas en `herramientas-ipod/genius_evaluar_v3.py`:
//! - Herencia intra-artista de `tagv` para pistas sin tags propios del mismo artista principal.
//! - Simetrización de Last.fm (`lf_can` y `simart` en ambas direcciones).
//! - Similitud de 2.º orden (`2-hop`) sobre los vecindarios de artistas similares (`simart`).
//! - Shrinkage conservador para candidatas ciegas en Last.fm (evita que pistas sin tags se inflen).
//! - Reducción de hubness por escalado local (CSLS).
//! - Penalización moderada de pistas muy saltadas (`skips > plays && skips >= 2`).
//! - Generación anclada en Sustain (`lista_v3`) con control de deriva y MMR.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::{Motor, Pista, PyRandom};

/// Pesos de las señales de similitud en Genius v3.
#[derive(Debug, Clone)]
pub struct PesosV3 {
    pub acustica: f64,
    pub lf_cancion: f64,
    pub lf_artista: f64,
    pub escena: f64,
    pub dos_saltos: f64,
    pub genero: f64,
    pub epoca: f64,
}

impl Default for PesosV3 {
    fn default() -> Self {
        Self {
            acustica: 0.20,
            lf_cancion: 0.24,
            lf_artista: 0.16,
            escena: 0.24,
            dos_saltos: 0.06,
            genero: 0.05,
            epoca: 0.05,
        }
    }
}

/// Configuración opt-in del motor Genius v3.
#[derive(Debug, Clone)]
pub struct OpcionesV3 {
    pub pesos: PesosV3,
    pub simetria_lastfm: bool,
    pub peso_rev_cancion: f64,
    pub peso_rev_artista: f64,
    pub herencia_tagv: bool,
    pub shrinkage_ciegas: bool,
    pub shrink_prior: f64,
    pub shrink_val: f64,
    pub csls_alpha: f64,
    pub csls_k: usize,
    pub castigo_skips: bool,
    pub castigo_skips_w: f64,
    pub colab_estricta: bool,
    pub compat: f64,
    pub k: usize,
    pub tope: usize,
    pub mmr_seed: f64,
    pub mmr_prev: f64,
    pub mmr_div: f64,
    pub mmr_ventana: usize,
}

impl Default for OpcionesV3 {
    fn default() -> Self {
        Self {
            pesos: PesosV3::default(),
            simetria_lastfm: true,
            peso_rev_cancion: 0.70,
            peso_rev_artista: 0.85,
            herencia_tagv: true,
            shrinkage_ciegas: true,
            shrink_prior: 0.25,
            shrink_val: 0.18,
            csls_alpha: 0.12,
            csls_k: 20,
            castigo_skips: true,
            castigo_skips_w: 0.08,
            colab_estricta: true,
            compat: 0.06,
            k: 32,
            tope: 2,
            mmr_seed: 0.72,
            mmr_prev: 0.28,
            mmr_div: 0.14,
            mmr_ventana: 6,
        }
    }
}

/// Vector disperso ordenado por identificador de dimensión para producto punto lineal.
type VecDisperso = Vec<(u32, f64)>;

/// Índice precalculado en memoria para consultas rápidas de Genius v3.
#[derive(Debug, Clone)]
pub struct IndiceV3 {
    opts: OpcionesV3,
    tagv: Vec<Option<VecDisperso>>,
    vec_2hop: Vec<Option<VecDisperso>>,
    lf_can: Vec<HashMap<usize, f64>>,
    has_lf_can: Vec<bool>,
    lf_art: Vec<HashMap<usize, f64>>,
    has_lf_art: Vec<bool>,
    /// Vectores de escena por artista solista para filtrar colaboraciones cruzadas.
    solo_art_tagv: HashMap<u32, VecDisperso>,
    es_colab: Vec<bool>,
    malas: Vec<bool>,
    /// Media de los top-k puntajes entrantes por pista (para escalado CSLS).
    csls_r: Vec<f64>,
}

fn coseno_ordenado(a: &[(u32, f64)], b: &[(u32, f64)]) -> f64 {
    let (mut i, mut j, mut suma) = (0usize, 0usize, 0.0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                suma += a[i].1 * b[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    suma
}

fn normalizar_l2(mut v: VecDisperso) -> Option<VecDisperso> {
    v.sort_by_key(|x| x.0);
    let norm = v.iter().map(|(_, x)| x * x).sum::<f64>().sqrt();
    if norm <= 0.0 {
        return None;
    }
    for (_, x) in &mut v {
        *x /= norm;
    }
    Some(v)
}

fn vacio(s: Option<&str>) -> bool {
    s.is_none_or(str::is_empty)
}

impl Motor {
    /// Precalcula las estructuras auxiliares de Genius v3 bajo demanda (no afecta a v2).
    #[must_use]
    pub fn preparar_v3(&self, opts: &OpcionesV3) -> IndiceV3 {
        let n = self.pistas.len();

        // 1. Vectores de escena ordenados (+ herencia intra-artista opcional).
        let mut pa_tags: HashMap<&str, HashMap<u32, (f64, usize)>> = HashMap::new();
        let mut tagv: Vec<Option<VecDisperso>> = Vec::with_capacity(n);
        for p in &self.pistas {
            if let Some((lista, _)) = &p.tagv {
                let mut ord = lista.clone();
                ord.sort_by_key(|x| x.0);
                if opts.herencia_tagv {
                    let acc = pa_tags.entry(p.pa.as_str()).or_default();
                    for &(t, w) in &ord {
                        let e = acc.entry(t).or_insert((0.0, 0));
                        e.0 += w;
                        e.1 += 1;
                    }
                }
                tagv.push(Some(ord));
            } else {
                tagv.push(None);
            }
        }
        if opts.herencia_tagv {
            let mut pa_norm: HashMap<&str, VecDisperso> = HashMap::with_capacity(pa_tags.len());
            for (pa, mapa) in pa_tags {
                let raw: VecDisperso = mapa
                    .into_iter()
                    .map(|(t, (s, c))| (t, s / c as f64))
                    .collect();
                if let Some(norm) = normalizar_l2(raw) {
                    pa_norm.insert(pa, norm);
                }
            }
            for (i, p) in self.pistas.iter().enumerate() {
                if tagv[i].is_none()
                    && let Some(imp) = pa_norm.get(p.pa.as_str())
                {
                    tagv[i] = Some(imp.clone());
                }
            }
        }

        // Mapa de artista solista -> vector tagv para `colab_estricta`.
        let mut solo_art_tagv: HashMap<u32, VecDisperso> = HashMap::new();
        for (i, p) in self.pistas.iter().enumerate() {
            if p.arts.len() == 1
                && let Some(tv) = &tagv[i]
            {
                solo_art_tagv.entry(p.arts[0]).or_insert_with(|| tv.clone());
            }
        }

        // 2. Índices rápidos para `lf_can` y `lf_art` (directos y simetrizados).
        let mut pa_nt_idxs: HashMap<(&str, &str), Vec<usize>> = HashMap::new();
        let mut pa_idxs: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut na_idxs: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, p) in self.pistas.iter().enumerate() {
            pa_nt_idxs
                .entry((p.pa.as_str(), p.nt.as_str()))
                .or_default()
                .push(i);
            pa_idxs.entry(p.pa.as_str()).or_default().push(i);
            na_idxs.entry(p.n_artist.as_str()).or_default().push(i);
        }

        let mut lf_can: Vec<HashMap<usize, f64>> = vec![HashMap::new(); n];
        let mut has_lf_can = vec![false; n];
        for (i, p) in self.pistas.iter().enumerate() {
            if !p.lf_can.is_empty() {
                has_lf_can[i] = true;
                for (clave, &val) in &p.lf_can {
                    if let Some((pa, nt)) = clave.split_once('\u{1f}')
                        && let Some(dests) = pa_nt_idxs.get(&(pa, nt))
                    {
                        for &j in dests {
                            let e = lf_can[i].entry(j).or_insert(0.0);
                            if val > *e {
                                *e = val;
                            }
                        }
                    }
                }
            }
        }

        let mut lf_art: Vec<HashMap<usize, f64>> = vec![HashMap::new(); n];
        let mut has_lf_art = vec![false; n];
        for (i, p) in self.pistas.iter().enumerate() {
            if !p.simart.is_empty() {
                has_lf_art[i] = true;
                for (art, &val) in &p.simart {
                    if let Some(dests) = pa_idxs.get(art.as_str()) {
                        for &j in dests {
                            let e = lf_art[i].entry(j).or_insert(0.0);
                            if val > *e {
                                *e = val;
                            }
                        }
                    }
                    if let Some(dests) = na_idxs.get(art.as_str()) {
                        for &j in dests {
                            let e = lf_art[i].entry(j).or_insert(0.0);
                            if val > *e {
                                *e = val;
                            }
                        }
                    }
                }
            }
        }

        if opts.simetria_lastfm {
            let mut rev_can: Vec<(usize, usize, f64)> = Vec::new();
            for (i, mapa) in lf_can.iter().enumerate() {
                for (&j, &v) in mapa {
                    if v > 0.0 {
                        rev_can.push((j, i, v * opts.peso_rev_cancion));
                    }
                }
            }
            for (j, i, v) in rev_can {
                let e = lf_can[j].entry(i).or_insert(0.0);
                if v > *e {
                    *e = v;
                }
            }

            let mut rev_art: Vec<(usize, usize, f64)> = Vec::new();
            for (i, mapa) in lf_art.iter().enumerate() {
                for (&j, &v) in mapa {
                    if v > 0.0 {
                        rev_art.push((j, i, v * opts.peso_rev_artista));
                    }
                }
            }
            for (j, i, v) in rev_art {
                let e = lf_art[j].entry(i).or_insert(0.0);
                if v > *e {
                    *e = v;
                }
            }
        }

        // 3. Vectores 2-hop sobre `simart`.
        let mut art_vocab: HashMap<String, u32> = HashMap::new();
        let mut intern_art = |s: &str| -> u32 {
            if let Some(&id) = art_vocab.get(s) {
                return id;
            }
            let id = u32::try_from(art_vocab.len()).unwrap_or(u32::MAX);
            art_vocab.insert(s.to_string(), id);
            id
        };
        let mut vec_2hop: Vec<Option<VecDisperso>> = Vec::with_capacity(n);
        for p in &self.pistas {
            if p.simart.is_empty() {
                vec_2hop.push(None);
                continue;
            }
            let mut mapa: HashMap<u32, f64> = HashMap::with_capacity(p.simart.len() + 1);
            for (k, &v) in &p.simart {
                let id = intern_art(k);
                let e = mapa.entry(id).or_insert(0.0);
                if v > *e {
                    *e = v;
                }
            }
            if !p.pa.is_empty() {
                let id = intern_art(&p.pa);
                let e = mapa.entry(id).or_insert(0.0);
                if 0.8 > *e {
                    *e = 0.8;
                }
            }
            let raw: VecDisperso = mapa.into_iter().collect();
            vec_2hop.push(normalizar_l2(raw));
        }

        let es_colab: Vec<bool> = self.pistas.iter().map(|p| p.arts.len() > 1).collect();
        let malas: Vec<bool> = self
            .pistas
            .iter()
            .map(|p| p.skips > p.plays && p.skips >= 2)
            .collect();

        let mut idx = IndiceV3 {
            opts: opts.clone(),
            tagv,
            vec_2hop,
            lf_can,
            has_lf_can,
            lf_art,
            has_lf_art,
            solo_art_tagv,
            es_colab,
            malas,
            csls_r: vec![0.0; n],
        };

        // 4. Escalado local CSLS (sin asignar matriz N x N completa en RAM).
        if opts.csls_alpha > 0.0 && opts.csls_k > 0 && n > 1 {
            idx.csls_r = self.calcular_csls_r(&idx, opts.csls_k);
        }
        idx
    }

    fn calcular_csls_r(&self, idx: &IndiceV3, k: usize) -> Vec<f64> {
        let n = self.pistas.len();
        // Top-k mayores puntajes entrantes por columna en buffers acotados de tamaño k.
        let mut tops: Vec<Vec<f64>> = vec![Vec::with_capacity(k); n];
        for s_i in 0..n {
            for (c_i, buf) in tops.iter_mut().enumerate() {
                if let Some(sc) = self.puntuar_par_v3(s_i, c_i, idx) {
                    if buf.len() < k {
                        buf.push(sc);
                    } else if let Some((pos_min, &val_min)) =
                        buf.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1))
                        && sc > val_min
                    {
                        buf[pos_min] = sc;
                    }
                }
            }
        }
        tops.into_iter()
            .map(|buf| {
                if buf.is_empty() {
                    0.0
                } else {
                    buf.iter().sum::<f64>() / buf.len() as f64
                }
            })
            .collect()
    }

    fn par_invalido_base(s: &Pista, c: &Pista, compat_obra: bool) -> bool {
        if s.id == c.id || (c.nt == s.nt && Self::comparten(s, c)) {
            return true;
        }
        compat_obra && c.obra == s.obra
    }

    /// Puntúa la relación dirigida `s -> c` en Genius v3 antes de aplicar el ajuste CSLS.
    /// Devuelve `None` si el par queda excluido por duplicado, obra o filtro de compatibilidad.
    fn puntuar_par_v3(&self, s_i: usize, c_i: usize, idx: &IndiceV3) -> Option<f64> {
        let s = &self.pistas[s_i];
        let c = &self.pistas[c_i];
        let opts = &idx.opts;
        if Self::par_invalido_base(s, c, self.config.obra) {
            return None;
        }

        let comparte = Self::comparten(s, c);
        let lf_can_val = if opts.simetria_lastfm {
            idx.lf_can[s_i].get(&c_i).copied()
        } else if idx.has_lf_can[s_i] {
            Some(idx.lf_can[s_i].get(&c_i).copied().unwrap_or(0.0))
        } else {
            None
        };
        let lf_can_pos = lf_can_val.unwrap_or(0.0);

        let lf_art_val = if comparte {
            Some(0.8)
        } else if opts.simetria_lastfm {
            let v = idx.lf_art[s_i].get(&c_i).copied();
            if v.is_some() || idx.has_lf_art[s_i] {
                Some(v.unwrap_or(0.0))
            } else {
                None
            }
        } else if idx.has_lf_art[s_i] {
            Some(idx.lf_art[s_i].get(&c_i).copied().unwrap_or(0.0))
        } else {
            None
        };
        let lf_art_pos = lf_art_val.unwrap_or(0.0);
        let directa = lf_can_pos > 0.0 || lf_art_pos > 0.05;

        let escena_val = match (&idx.tagv[s_i], &idx.tagv[c_i]) {
            (Some(ta), Some(tb)) if !ta.is_empty() && !tb.is_empty() => {
                Some(coseno_ordenado(ta, tb))
            }
            _ => None,
        };

        if opts.compat > 0.0
            && let Some(esc) = escena_val
            && esc < opts.compat
            && !directa
        {
            return None;
        }

        if opts.colab_estricta
            && idx.es_colab[c_i]
            && let Some(ta) = &idx.tagv[s_i]
            && !ta.is_empty()
        {
            let mut min_colab: Option<f64> = None;
            for art in &c.arts {
                if let Some(tb) = idx.solo_art_tagv.get(art) {
                    let v = coseno_ordenado(ta, tb);
                    min_colab = Some(min_colab.map_or(v, |m| m.min(v)));
                }
            }
            if let Some(mc) = min_colab {
                let esc_eff = escena_val.map_or(mc, |e| e.min(mc));
                if esc_eff < opts.compat && lf_can_pos <= 0.0 {
                    return None;
                }
            }
        }

        let ac_val = Self::acustica(s, c);
        let dos_saltos_val = if opts.pesos.dos_saltos > 0.0 {
            match (&idx.vec_2hop[s_i], &idx.vec_2hop[c_i]) {
                (Some(a), Some(b)) => Some(coseno_ordenado(a, b)),
                _ => None,
            }
        } else {
            None
        };
        let gen_val = match (s.genre.as_deref(), c.genre.as_deref()) {
            (Some(g1), Some(g2)) if !g1.is_empty() && !g2.is_empty() => Some(self.familia(g1, g2)),
            _ => None,
        };
        let epoca_val = match (s.year, c.year) {
            (Some(y1), Some(y2)) if y1 != 0 && y2 != 0 => {
                let r = (y1 - y2) as f64 / 8.0;
                Some((-(r * r)).exp())
            }
            _ => None,
        };

        let p = &opts.pesos;
        let senales = [
            (p.acustica, ac_val),
            (p.lf_cancion, lf_can_val),
            (p.lf_artista, lf_art_val),
            (p.escena, escena_val),
            (p.dos_saltos, dos_saltos_val),
            (p.genero, gen_val),
            (p.epoca, epoca_val),
        ];

        let mut num = 0.0;
        let mut den = 0.0;
        for (w, v) in senales {
            if w > 0.0
                && let Some(val) = v
            {
                num += w * val;
                den += w;
            }
        }

        if opts.shrinkage_ciegas
            && idx.tagv[s_i].is_some()
            && idx.tagv[c_i].is_none()
            && idx.vec_2hop[c_i].is_none()
            && !comparte
            && lf_can_pos <= 0.0
            && lf_art_pos <= 0.05
        {
            num += opts.shrink_prior * opts.shrink_val;
            den += opts.shrink_prior;
        }

        let mut total = if den > 0.0 { num / den } else { 0.0 };

        if self.config.version_asim {
            if c.vtipo != "estudio" && c.vtipo != s.vtipo {
                total -= 0.15;
            }
        } else if c.vtipo != s.vtipo {
            total -= 0.15;
        }
        if !vacio(s.idioma.as_deref()) && !vacio(c.idioma.as_deref()) && s.idioma != c.idioma {
            total -= 0.10;
        }
        if opts.castigo_skips && idx.malas[c_i] {
            total -= opts.castigo_skips_w;
        }
        Some(total)
    }

    /// Puntajes ordenados de `semilla` con ajuste CSLS aplicado (v3).
    #[must_use]
    pub fn puntajes_v3(&self, semilla: i64, idx: &IndiceV3) -> Vec<(f64, i64)> {
        let Some(&si) = self.indice.get(&semilla) else {
            return Vec::new();
        };
        let alpha = idx.opts.csls_alpha;
        let mut puntos = Vec::with_capacity(self.pistas.len());
        for ci in 0..self.pistas.len() {
            if let Some(base) = self.puntuar_par_v3(si, ci, idx) {
                let sc = if alpha > 0.0 {
                    base - alpha * idx.csls_r[ci]
                } else {
                    base
                };
                puntos.push((sc, self.pistas[ci].id));
            }
        }
        puntos.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        puntos
    }

    /// Top `k` candidatas de `semilla` en Genius v3 (compatible con el grafo del iPod).
    #[must_use]
    pub fn candidatas_v3(&self, semilla: i64, idx: &IndiceV3) -> Vec<i64> {
        let Some(&si) = self.indice.get(&semilla) else {
            return Vec::new();
        };
        let s = &self.pistas[si];
        let mut salida = Vec::new();
        let mut cuenta: HashMap<u32, usize> = HashMap::new();
        let mut obras: HashSet<i64> = HashSet::from([s.obra]);
        for (_, cid) in self.puntajes_v3(semilla, idx) {
            let c = &self.pistas[self.indice[&cid]];
            if self.config.obra && !obras.insert(c.obra) {
                continue;
            }
            let lleno = c.arts.iter().any(|a| {
                let tope = if s.arts.contains(a) { 1 } else { idx.opts.tope };
                cuenta.get(a).copied().unwrap_or(0) >= tope
            });
            if lleno {
                continue;
            }
            for a in &c.arts {
                *cuenta.entry(*a).or_insert(0) += 1;
            }
            salida.push(cid);
            if salida.len() >= idx.opts.k {
                break;
            }
        }
        salida
    }

    /// Grafo completo de candidatas v3 para todas las pistas cargadas.
    #[must_use]
    pub fn grafo_completo_v3(&self, idx: &IndiceV3) -> HashMap<i64, Vec<i64>> {
        self.pistas
            .iter()
            .map(|p| (p.id, self.candidatas_v3(p.id, idx)))
            .collect()
    }

    /// Simula la generación de lista del firmware del iPod sobre el grafo v3.
    #[must_use]
    pub fn lista_firmware_v3(
        &self,
        semilla: i64,
        largo: usize,
        variante: u64,
        idx: &IndiceV3,
    ) -> Vec<i64> {
        if !self.contiene(semilla) {
            return Vec::new();
        }
        let mut grafo: HashMap<i64, Vec<i64>> = HashMap::new();
        let primeras = self.candidatas_v3(semilla, idx);
        for &x in &primeras {
            grafo.insert(x, self.candidatas_v3(x, idx));
        }
        grafo.insert(semilla, primeras);
        self.simular(semilla, &grafo, largo, variante)
    }

    /// Lista anclada en Sustain (v3) con control de deriva y diversificación MMR.
    #[must_use]
    pub fn lista_v3(&self, semilla: i64, largo: usize, variante: u64, idx: &IndiceV3) -> Vec<i64> {
        let Some(&si) = self.indice.get(&semilla) else {
            return Vec::new();
        };
        if largo == 0 {
            return Vec::new();
        }
        let mut rng = PyRandom::new(
            semilla
                .unsigned_abs()
                .wrapping_add(variante.wrapping_mul(1_000_003)),
        );
        let primeras = self.candidatas_v3(semilla, idx);
        let mut grafo: HashMap<usize, Vec<usize>> = HashMap::new();
        let cands_seed_idx: Vec<usize> = primeras
            .iter()
            .filter_map(|id| self.indice.get(id).copied())
            .collect();
        for &x in &cands_seed_idx {
            let sub = self
                .candidatas_v3(self.pistas[x].id, idx)
                .into_iter()
                .filter_map(|id| self.indice.get(&id).copied())
                .collect();
            grafo.insert(x, sub);
        }
        grafo.insert(si, cands_seed_idx);

        // Pool inicial (1.º y 2.º salto filtrados por compatibilidad contra la semilla).
        let mut pool: Vec<usize> = Vec::new();
        let mut en_pool: HashSet<usize> = HashSet::from([si]);
        if let Some(adj) = grafo.get(&si) {
            for &x in adj {
                if en_pool.insert(x) {
                    pool.push(x);
                }
            }
            for &x in adj.iter().take(15) {
                if let Some(sub) = grafo.get(&x) {
                    for &y in sub.iter().take(16) {
                        if en_pool.insert(y) && self.puntuar_par_v3(si, y, idx).is_some() {
                            pool.push(y);
                        }
                    }
                }
            }
        }

        // Caché de puntajes par-a-par usados por MMR para evitar recalcular dentro de una misma lista.
        let mut cache_par: HashMap<(usize, usize), f64> = HashMap::new();
        let mut puntaje_par = |a: usize, b: usize| -> f64 {
            if let Some(&v) = cache_par.get(&(a, b)) {
                return v;
            }
            let v = self.puntuar_par_v3(a, b, idx).unwrap_or(-0.2);
            cache_par.insert((a, b), v);
            v
        };

        let s_pista = &self.pistas[si];
        let mut lista_idx = vec![si];
        let mut vistos: HashSet<usize> = HashSet::from([si]);
        let mut obras_vistas: HashSet<i64> = HashSet::from([s_pista.obra]);
        let mut art_counts: HashMap<u32, usize> = HashMap::new();
        let (mut dist_art, mut dist_alb) = (6usize, 10usize);

        while lista_idx.len() < largo {
            let prev = lista_idx[lista_idx.len() - 1];
            let win_start = lista_idx.len().saturating_sub(idx.opts.mmr_ventana);
            let win = &lista_idx[win_start..];
            let mut cands: Vec<(f64, i64, usize)> = Vec::new();

            for &cid in &pool {
                if vistos.contains(&cid) {
                    continue;
                }
                let c = &self.pistas[cid];
                if self.config.obra && obras_vistas.contains(&c.obra) {
                    continue;
                }
                if c.arts.iter().any(|a| {
                    let tope = if s_pista.arts.contains(a) {
                        1
                    } else {
                        idx.opts.tope
                    };
                    art_counts.get(a).copied().unwrap_or(0) >= tope
                }) {
                    continue;
                }
                let d_art = lista_idx.len().saturating_sub(dist_art);
                if lista_idx[d_art..]
                    .iter()
                    .any(|&x| Self::comparten(&self.pistas[x], c))
                {
                    continue;
                }
                let d_alb = lista_idx.len().saturating_sub(dist_alb);
                if lista_idx[d_alb..]
                    .iter()
                    .any(|&x| self.pistas[x].alb == c.alb)
                {
                    continue;
                }

                let s_seed = puntaje_par(si, cid);
                let s_prev = puntaje_par(prev, cid);
                let mut s_win = 0.0_f64;
                for &u in win {
                    s_win = s_win.max(puntaje_par(u, cid));
                }
                let val = idx.opts.mmr_seed * s_seed + idx.opts.mmr_prev * s_prev
                    - idx.opts.mmr_div * s_win.max(0.0);
                cands.push((val, c.id, cid));
            }

            if cands.is_empty() {
                if dist_art <= 1 && dist_alb <= 1 {
                    break;
                }
                dist_art = dist_art.saturating_sub(1).max(1);
                dist_alb = dist_alb.saturating_sub(1).max(1);
                continue;
            }

            cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
            let pos = if variante > 0 && cands.len() >= 3 {
                (rng.random() * 3.0) as usize % 3
            } else if cands.len() >= 2 && rng.random() < 0.15 {
                1
            } else {
                0
            };
            let elegida = cands[pos].2;
            lista_idx.push(elegida);
            vistos.insert(elegida);
            obras_vistas.insert(self.pistas[elegida].obra);
            for &a in &self.pistas[elegida].arts {
                *art_counts.entry(a).or_insert(0) += 1;
            }
            let sub = grafo.entry(elegida).or_insert_with(|| {
                self.candidatas_v3(self.pistas[elegida].id, idx)
                    .into_iter()
                    .filter_map(|id| self.indice.get(&id).copied())
                    .collect()
            });
            for &y in sub.iter().take(12) {
                if en_pool.insert(y) && self.puntuar_par_v3(si, y, idx).is_some() {
                    pool.push(y);
                }
            }
        }

        lista_idx.into_iter().map(|i| self.pistas[i].id).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn motor_prueba() -> Motor {
        // Pistas sintéticas diseñadas para aislar cada mecanismo de v3:
        // - 1: semilla rock con tagv y simart hacia 2, pero SIN enlace saliente a 3.
        // - 2: rock similar directo.
        // - 3: rock del mismo estilo que SÍ enlaza inversamente hacia 1 (asimetría).
        // - 4: rock del mismo artista principal "a1" pero SIN tagv propio (prueba herencia).
        // - 5: artista "a5" conectado vía 2-hop con 1 (ambos comparten vecino "hub_ref").
        // - 6: pista ciega (sin tagv ni simart) con género rock (candidata a super-hub sin shrinkage).
        // - 7: pista muy saltada (skips=5, plays=1).
        // - 8: pop incompatible.
        // - 10..35: relleno rock variado para probar listas largas de 25+.
        let mut pistas = vec![
            r#"{"id":1,"arts":["a1"],"nt":"t1","pa":"a1","n_artist":"a1","alb":"al1","obra":1,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":10,"skips":0,"z":[0.1,0.2,0.3],"tagv":[["rock",0.9],["indie",0.4]],"simart":{"a2":0.8,"sharedref":0.9},"lf_can":{}}"#.to_string(),
            r#"{"id":2,"arts":["a2"],"nt":"t2","pa":"a2","n_artist":"a2","alb":"al2","obra":2,"vtipo":"estudio","idioma":"es","genre":"rock","year":2011,"plays":8,"skips":0,"z":[0.1,0.2,0.35],"tagv":[["rock",0.85],["indie",0.45]],"simart":{"a1":0.8},"lf_can":{}}"#.to_string(),
            r#"{"id":3,"arts":["a3"],"nt":"t3","pa":"a3","n_artist":"a3","alb":"al3","obra":3,"vtipo":"estudio","idioma":"es","genre":"rock","year":2012,"plays":5,"skips":0,"z":[0.1,0.2,0.4],"tagv":[["rock",0.8],["indie",0.5]],"simart":{"a1":0.9},"lf_can":{"a1\u001ft1":0.8}}"#.to_string(),
            r#"{"id":4,"arts":["a1"],"nt":"t4","pa":"a1","n_artist":"a1","alb":"al4","obra":4,"vtipo":"estudio","idioma":"es","genre":"rock","year":2012,"plays":3,"skips":0,"z":[0.1,0.2,0.3],"tagv":null,"simart":{},"lf_can":{}}"#.to_string(),
            r#"{"id":5,"arts":["a5"],"nt":"t5","pa":"a5","n_artist":"a5","alb":"al5","obra":5,"vtipo":"estudio","idioma":"es","genre":"rock","year":2013,"plays":4,"skips":0,"z":[0.1,0.2,0.32],"tagv":[["rock",0.7],["indie",0.6]],"simart":{"sharedref":0.9},"lf_can":{}}"#.to_string(),
            r#"{"id":6,"arts":["a6"],"nt":"t6","pa":"a6","n_artist":"a6","alb":"al6","obra":6,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":2,"skips":0,"z":[0.1,0.2,0.3],"tagv":null,"simart":{},"lf_can":{}}"#.to_string(),
            r#"{"id":7,"arts":["a7"],"nt":"t7","pa":"a7","n_artist":"a7","alb":"al7","obra":7,"vtipo":"estudio","idioma":"es","genre":"rock","year":2010,"plays":1,"skips":5,"z":[0.1,0.2,0.3],"tagv":[["rock",0.9],["indie",0.4]],"simart":{"a2":0.8},"lf_can":{}}"#.to_string(),
            r#"{"id":8,"arts":["a8"],"nt":"t8","pa":"a8","n_artist":"a8","alb":"al8","obra":8,"vtipo":"estudio","idioma":"es","genre":"pop","year":2020,"plays":20,"skips":0,"z":[0.9,0.9,0.9],"tagv":[["pop",1.0]],"simart":{},"lf_can":{}}"#.to_string(),
        ];
        for i in 10..40 {
            pistas.push(format!(
                r#"{{"id":{i},"arts":["ar{i}"],"nt":"t{i}","pa":"ar{i}","n_artist":"ar{i}","alb":"al{i}","obra":{i},"vtipo":"estudio","idioma":"es","genre":"rock","year":{yr},"plays":3,"skips":0,"z":[0.1,0.2,{z}],"tagv":[["rock",0.85],["indie",0.35]],"simart":{{"sharedref":0.5}},"lf_can":{{}}}}"#,
                yr = 2005 + (i % 15),
                z = 0.25 + (i % 7) as f64 * 0.03
            ));
        }
        let json = format!(
            r#"{{"version":1,"config":{{"nombre":"v2.1","pesos":{{"acustica":0.22,"lf_cancion":0.25,"lf_artista":0.18,"escena":0.25,"genero":0.05,"epoca":0.05}},"dinamico":true,"k":32,"tope":2,"compat":0.06,"idioma":"castigo","obra":true,"version_asim":true}},"familias":[["rock","indie"]],"pistas":[{}]}}"#,
            pistas.join(",")
        );
        Motor::desde_json(json.as_bytes()).unwrap()
    }

    #[test]
    fn v3_no_altera_v2_por_omision() {
        let m = motor_prueba();
        let v2_antes = m.candidatas(1);
        let idx = m.preparar_v3(&OpcionesV3::default());
        let v2_despues = m.candidatas(1);
        assert_eq!(v2_antes, v2_despues);
        let v3_cands = m.candidatas_v3(1, &idx);
        assert!(!v3_cands.is_empty());
        assert!(!v3_cands.contains(&8), "pop incompatible debe quedar fuera");
    }

    #[test]
    fn v3_simetria_y_2hop_y_herencia_y_skips_funcionan() {
        let m = motor_prueba();
        let opts = OpcionesV3 {
            csls_alpha: 0.0,
            ..OpcionesV3::default()
        };
        let idx = m.preparar_v3(&opts);

        // Herencia: pista 4 sin tagv hereda de artista a1.
        assert!(idx.tagv[m.indice[&4]].is_some());

        let puntajes: HashMap<i64, f64> = m
            .puntajes_v3(1, &idx)
            .into_iter()
            .map(|(s, id)| (id, s))
            .collect();
        // Pista 3 tiene enlace inverso hacia 1 -> debe puntuar muy alto (simetría Last.fm).
        assert!(puntajes[&3] > puntajes[&10]);
        // Pista 5 comparte vecino "sharedref" -> 2-hop la favorece frente a pista sin 2-hop fuerte.
        assert!(
            puntajes[&5] > puntajes[&6],
            "2-hop + shrinkage debe superar pista ciega 6"
        );
        // Pista 7 (skips=5 > plays=1) debe recibir castigo respecto a pista equivalente 2.
        assert!(puntajes[&2] > puntajes[&7]);
    }

    #[test]
    fn v3_csls_reduce_sesgo_de_hub_y_lista_v3_respeta_reglas() {
        let m = motor_prueba();
        let idx_csls = m.preparar_v3(&OpcionesV3::default());
        assert!(idx_csls.csls_r.iter().any(|&r| r > 0.0));

        let lista = m.lista_v3(1, 25, 0, &idx_csls);
        assert_eq!(lista[0], 1);
        assert_eq!(lista.len(), 25);
        let unicos: HashSet<i64> = lista.iter().copied().collect();
        assert_eq!(unicos.len(), 25);
        assert!(!unicos.contains(&8));
        assert_eq!(
            lista,
            m.lista_v3(1, 25, 0, &idx_csls),
            "determinista con variante=0"
        );
    }
}
