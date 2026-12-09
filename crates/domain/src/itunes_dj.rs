// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

//! Sustain300e: motor de dominio para iTunes DJ (Party Shuffle) al estilo iTunes 8-10.
//! Mantiene la historia de recién tocadas, la canción actual y las próximas N pistas
//! autorrellenables con preferencia opcional por canciones con más estrellas.

use std::collections::{HashSet, VecDeque};

use crate::{ItunesDjSettings, PlayableId, TrackId};

pub const ITUNES_DJ_MAX_RECENT_HISTORY: usize = 15;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ItunesDjEntryOrigin {
    Auto,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItunesDjEntry {
    pub entry_id: u64,
    pub track_id: TrackId,
    pub origin: ItunesDjEntryOrigin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItunesDjCandidate {
    pub track_id: TrackId,
    pub rating_stars: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItunesDjSnapshot {
    pub settings: ItunesDjSettings,
    pub recent: Vec<ItunesDjEntry>,
    pub current: Option<ItunesDjEntry>,
    pub upcoming: Vec<ItunesDjEntry>,
    pub is_active_playback_source: bool,
}

/// Peso de selección aleatoria según estrellas cuando "dar preferencia a canciones con más estrellas"
/// está activo. Sin preferencia, todas las canciones tienen peso uniforme `1`.
pub fn rating_weight(stars: u8, prefer_higher_rated: bool) -> u32 {
    if !prefer_higher_rated {
        return 1;
    }
    match stars {
        0 => 2,
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        _ => 16,
    }
}

/// Cola de iTunes DJ con estado perezoso: no genera pistas ni consume CPU mientras
/// `initialized` sea `false`.
#[derive(Clone, Debug)]
pub struct ItunesDjQueue {
    initialized: bool,
    recent: VecDeque<ItunesDjEntry>,
    current: Option<ItunesDjEntry>,
    upcoming: Vec<ItunesDjEntry>,
    next_entry_id: u64,
    rng_state: u64,
}

impl Default for ItunesDjQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl ItunesDjQueue {
    pub fn new() -> Self {
        Self::new_with_seed(0x9E37_79B9_7F4A_7C15)
    }

    pub fn new_with_seed(seed: u64) -> Self {
        Self {
            initialized: false,
            recent: VecDeque::new(),
            current: None,
            upcoming: Vec::new(),
            next_entry_id: 1,
            rng_state: normalize_seed(seed),
        }
    }

    pub fn reseed(&mut self, seed: u64) {
        self.rng_state = normalize_seed(seed);
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn ensure_initialized(
        &mut self,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) {
        if !self.initialized {
            self.initialized = true;
            self.refill(candidates, settings);
        }
    }

    pub fn visible_recent(&self, recent_count: u8) -> Vec<ItunesDjEntry> {
        let count = usize::from(recent_count).min(self.recent.len());
        let skip = self.recent.len().saturating_sub(count);
        self.recent.iter().skip(skip).copied().collect()
    }

    pub fn current(&self) -> Option<ItunesDjEntry> {
        self.current
    }

    pub fn upcoming(&self) -> &[ItunesDjEntry] {
        &self.upcoming
    }

    pub fn entry_by_id(&self, entry_id: u64) -> Option<ItunesDjEntry> {
        if let Some(current) = self.current
            && current.entry_id == entry_id
        {
            return Some(current);
        }
        self.upcoming
            .iter()
            .find(|entry| entry.entry_id == entry_id)
            .copied()
            .or_else(|| {
                self.recent
                    .iter()
                    .find(|entry| entry.entry_id == entry_id)
                    .copied()
            })
    }

    pub fn snapshot(
        &self,
        settings: ItunesDjSettings,
        is_active_playback_source: bool,
    ) -> ItunesDjSnapshot {
        ItunesDjSnapshot {
            settings,
            recent: self.visible_recent(settings.recent_count),
            current: self.current,
            upcoming: self.upcoming.clone(),
            is_active_playback_source,
        }
    }

    pub fn queue_order(&self) -> Vec<PlayableId> {
        self.current
            .into_iter()
            .chain(self.upcoming.iter().copied())
            .map(|entry| PlayableId::Library(entry.track_id))
            .collect()
    }

    pub fn refill(&mut self, candidates: &[ItunesDjCandidate], settings: ItunesDjSettings) {
        let target = usize::from(settings.normalized().upcoming_count);
        if self.upcoming.len() >= target || candidates.is_empty() {
            return;
        }

        while self.upcoming.len() < target {
            let active_set = self.active_track_ids();
            let recent_set: HashSet<TrackId> = self.recent.iter().map(|e| e.track_id).collect();

            // Nivel 1: evitar repetir pistas actuales, próximas o recién tocadas.
            let primary: Vec<ItunesDjCandidate> = candidates
                .iter()
                .copied()
                .filter(|c| !active_set.contains(&c.track_id) && !recent_set.contains(&c.track_id))
                .collect();

            let pool = if !primary.is_empty() {
                primary
            } else {
                // Nivel 2: si la fuente es pequeña, permitir reutilizar de `recent` pero nunca
                // duplicar dentro de `[current] + upcoming`.
                candidates
                    .iter()
                    .copied()
                    .filter(|c| !active_set.contains(&c.track_id))
                    .collect()
            };

            let Some(chosen) = self.weighted_pick(&pool, settings.prefer_higher_rated) else {
                break;
            };
            let entry = self.make_entry(chosen, ItunesDjEntryOrigin::Auto);
            self.upcoming.push(entry);
        }
    }

    pub fn start_or_activate_entry(
        &mut self,
        entry_id: Option<u64>,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> Option<TrackId> {
        self.ensure_initialized(candidates, settings);
        match entry_id {
            Some(id) => {
                if let Some(current) = self.current
                    && current.entry_id == id
                {
                    return Some(current.track_id);
                }
                if let Some(pos) = self.upcoming.iter().position(|entry| entry.entry_id == id) {
                    let chosen = self.upcoming.remove(pos);
                    self.push_current_to_recent();
                    self.current = Some(chosen);
                    self.refill(candidates, settings);
                    return Some(chosen.track_id);
                }
                if let Some(recent_entry) = self
                    .recent
                    .iter()
                    .find(|entry| entry.entry_id == id)
                    .copied()
                {
                    self.push_current_to_recent();
                    let new_entry =
                        self.make_entry(recent_entry.track_id, ItunesDjEntryOrigin::Manual);
                    self.current = Some(new_entry);
                    self.refill(candidates, settings);
                    return Some(new_entry.track_id);
                }
                self.current.map(|entry| entry.track_id)
            }
            None => {
                if let Some(current) = self.current {
                    return Some(current.track_id);
                }
                if !self.upcoming.is_empty() {
                    let first = self.upcoming.remove(0);
                    self.current = Some(first);
                    self.refill(candidates, settings);
                    return Some(first.track_id);
                }
                None
            }
        }
    }

    pub fn play_track_now(
        &mut self,
        track_id: TrackId,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> ItunesDjEntry {
        self.initialized = true;
        self.push_current_to_recent();
        let entry = self.make_entry(track_id, ItunesDjEntryOrigin::Manual);
        self.current = Some(entry);
        // Si la misma canción estaba como automática en próximas, evitar repetirla de inmediato.
        self.upcoming.retain(|item| {
            !(item.track_id == track_id && item.origin == ItunesDjEntryOrigin::Auto)
        });
        self.refill(candidates, settings);
        entry
    }

    pub fn advance_next(
        &mut self,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> Option<TrackId> {
        self.ensure_initialized(candidates, settings);
        self.push_current_to_recent();
        if self.upcoming.is_empty() {
            self.refill(candidates, settings);
        }
        if self.upcoming.is_empty() {
            self.current = None;
            return None;
        }
        let next = self.upcoming.remove(0);
        self.current = Some(next);
        self.refill(candidates, settings);
        Some(next.track_id)
    }

    pub fn advance_to_expected(
        &mut self,
        expected: TrackId,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> bool {
        if self.upcoming.first().map(|entry| entry.track_id) == Some(expected) {
            self.advance_next(candidates, settings);
            true
        } else {
            false
        }
    }

    pub fn step_previous(&mut self) -> Option<TrackId> {
        let prev = self.recent.pop_back()?;
        if let Some(current) = self.current.take() {
            self.upcoming.insert(0, current);
        }
        self.current = Some(prev);
        Some(prev.track_id)
    }

    pub fn play_next(
        &mut self,
        track_ids: &[TrackId],
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) {
        if track_ids.is_empty() {
            return;
        }
        self.ensure_initialized(candidates, settings);
        let manual_entries: Vec<ItunesDjEntry> = track_ids
            .iter()
            .copied()
            .map(|track_id| self.make_entry(track_id, ItunesDjEntryOrigin::Manual))
            .collect();
        let added_set: HashSet<TrackId> = track_ids.iter().copied().collect();
        self.upcoming.retain(|entry| {
            !(entry.origin == ItunesDjEntryOrigin::Auto && added_set.contains(&entry.track_id))
        });
        self.upcoming.splice(0..0, manual_entries);
        self.trim_auto_excess(settings);
        self.refill(candidates, settings);
    }

    pub fn add_tracks(
        &mut self,
        track_ids: &[TrackId],
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) {
        if track_ids.is_empty() {
            return;
        }
        self.ensure_initialized(candidates, settings);
        let manual_entries: Vec<ItunesDjEntry> = track_ids
            .iter()
            .copied()
            .map(|track_id| self.make_entry(track_id, ItunesDjEntryOrigin::Manual))
            .collect();
        self.upcoming.extend(manual_entries);
    }

    pub fn remove_upcoming(
        &mut self,
        entry_id: u64,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> bool {
        let Some(pos) = self
            .upcoming
            .iter()
            .position(|entry| entry.entry_id == entry_id)
        else {
            return false;
        };
        self.upcoming.remove(pos);
        self.refill(candidates, settings);
        true
    }

    pub fn remove_upcoming_by_track_id(
        &mut self,
        track_id: TrackId,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) -> bool {
        let Some(pos) = self
            .upcoming
            .iter()
            .position(|entry| entry.track_id == track_id)
        else {
            return false;
        };
        self.upcoming.remove(pos);
        self.refill(candidates, settings);
        true
    }

    pub fn move_upcoming(
        &mut self,
        entry_id: u64,
        target_entry_id: u64,
        place_after: bool,
    ) -> bool {
        if entry_id == target_entry_id {
            return false;
        }
        let Some(from) = self
            .upcoming
            .iter()
            .position(|entry| entry.entry_id == entry_id)
        else {
            return false;
        };
        if !self
            .upcoming
            .iter()
            .any(|entry| entry.entry_id == target_entry_id)
        {
            return false;
        }
        let mut entry = self.upcoming.remove(from);
        entry.origin = ItunesDjEntryOrigin::Manual;
        let Some(target_pos) = self
            .upcoming
            .iter()
            .position(|item| item.entry_id == target_entry_id)
        else {
            self.upcoming.insert(from, entry);
            return false;
        };
        let insert_at = if place_after {
            target_pos + 1
        } else {
            target_pos
        };
        self.upcoming.insert(insert_at, entry);
        true
    }

    pub fn move_upcoming_step(&mut self, entry_id: u64, delta: isize) -> bool {
        let Some(from) = self
            .upcoming
            .iter()
            .position(|entry| entry.entry_id == entry_id)
        else {
            return false;
        };
        let Some(to) = from.checked_add_signed(delta) else {
            return false;
        };
        if to >= self.upcoming.len() || to == from {
            return false;
        }
        let mut entry = self.upcoming.remove(from);
        entry.origin = ItunesDjEntryOrigin::Manual;
        self.upcoming.insert(to, entry);
        true
    }

    pub fn refresh_upcoming(
        &mut self,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) {
        self.initialized = true;
        self.upcoming.clear();
        self.refill(candidates, settings);
    }

    pub fn apply_settings_change(
        &mut self,
        previous: ItunesDjSettings,
        next: ItunesDjSettings,
        candidates: &[ItunesDjCandidate],
    ) {
        if !self.initialized {
            return;
        }
        let next = next.normalized();
        if previous.source != next.source
            || previous.prefer_higher_rated != next.prefer_higher_rated
        {
            self.upcoming
                .retain(|entry| entry.origin == ItunesDjEntryOrigin::Manual);
            self.refill(candidates, next);
            return;
        }
        if previous.upcoming_count != next.upcoming_count {
            if next.upcoming_count > previous.upcoming_count {
                self.refill(candidates, next);
            } else {
                self.trim_auto_excess(next);
            }
        }
    }

    pub fn prune_unavailable(
        &mut self,
        is_available: impl Fn(TrackId) -> bool,
        candidates: &[ItunesDjCandidate],
        settings: ItunesDjSettings,
    ) {
        if !self.initialized {
            return;
        }
        self.recent.retain(|entry| is_available(entry.track_id));
        self.upcoming.retain(|entry| is_available(entry.track_id));
        if let Some(current) = self.current
            && !is_available(current.track_id)
        {
            self.current = None;
        }
        self.refill(candidates, settings);
    }

    fn trim_auto_excess(&mut self, settings: ItunesDjSettings) {
        let target = usize::from(settings.normalized().upcoming_count);
        while self.upcoming.len() > target {
            let Some(last_auto) = self
                .upcoming
                .iter()
                .rposition(|entry| entry.origin == ItunesDjEntryOrigin::Auto)
            else {
                break;
            };
            self.upcoming.remove(last_auto);
        }
    }

    fn push_current_to_recent(&mut self) {
        if let Some(current) = self.current.take() {
            self.recent.push_back(current);
            while self.recent.len() > ITUNES_DJ_MAX_RECENT_HISTORY {
                self.recent.pop_front();
            }
        }
    }

    fn active_track_ids(&self) -> HashSet<TrackId> {
        let mut set: HashSet<TrackId> = self.upcoming.iter().map(|entry| entry.track_id).collect();
        if let Some(current) = self.current {
            set.insert(current.track_id);
        }
        set
    }

    fn make_entry(&mut self, track_id: TrackId, origin: ItunesDjEntryOrigin) -> ItunesDjEntry {
        let entry_id = self.next_entry_id;
        self.next_entry_id = self.next_entry_id.saturating_add(1);
        ItunesDjEntry {
            entry_id,
            track_id,
            origin,
        }
    }

    fn weighted_pick(
        &mut self,
        pool: &[ItunesDjCandidate],
        prefer_higher_rated: bool,
    ) -> Option<TrackId> {
        if pool.is_empty() {
            return None;
        }
        if !prefer_higher_rated {
            let idx = (self.next_u64() % pool.len() as u64) as usize;
            return Some(pool[idx].track_id);
        }
        let total: u64 = pool
            .iter()
            .map(|c| u64::from(rating_weight(c.rating_stars, true)))
            .sum();
        if total == 0 {
            let idx = (self.next_u64() % pool.len() as u64) as usize;
            return Some(pool[idx].track_id);
        }
        let mut draw = self.next_u64() % total;
        for candidate in pool {
            let w = u64::from(rating_weight(candidate.rating_stars, true));
            if draw < w {
                return Some(candidate.track_id);
            }
            draw -= w;
        }
        pool.last().map(|c| c.track_id)
    }

    fn next_u64(&mut self) -> u64 {
        // SplitMix64: ligero, determinista y sin dependencias externas.
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn normalize_seed(seed: u64) -> u64 {
    if seed == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        seed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tid(raw: i64) -> TrackId {
        TrackId::new(raw).expect("positive track id")
    }

    fn candidates(count: i64) -> Vec<ItunesDjCandidate> {
        (1..=count)
            .map(|id| ItunesDjCandidate {
                track_id: tid(id),
                rating_stars: 0,
            })
            .collect()
    }

    #[test]
    fn lazy_until_initialized_and_fills_configurable_counts() {
        let pool = candidates(40);
        for count in [10u8, 15, 25] {
            let settings = ItunesDjSettings {
                upcoming_count: count,
                ..Default::default()
            };
            let mut dj = ItunesDjQueue::new_with_seed(42);
            assert!(!dj.is_initialized());
            assert!(dj.upcoming().is_empty());

            dj.ensure_initialized(&pool, settings);
            assert!(dj.is_initialized());
            assert_eq!(dj.upcoming().len(), usize::from(count));

            let unique: HashSet<TrackId> = dj.upcoming().iter().map(|e| e.track_id).collect();
            assert_eq!(unique.len(), usize::from(count));
        }
    }

    #[test]
    fn advance_and_step_previous_maintain_recent_and_refill_upcoming() {
        let pool = candidates(40);
        let settings = ItunesDjSettings {
            recent_count: 5,
            upcoming_count: 10,
            ..Default::default()
        };
        let mut dj = ItunesDjQueue::new_with_seed(123);
        let first = dj
            .start_or_activate_entry(None, &pool, settings)
            .expect("first");
        assert_eq!(dj.current().map(|e| e.track_id), Some(first));
        assert_eq!(dj.upcoming().len(), 10);
        assert!(dj.visible_recent(settings.recent_count).is_empty());

        let expected_second = dj.upcoming()[0].track_id;
        let second = dj.advance_next(&pool, settings).expect("second");
        assert_eq!(second, expected_second);
        assert_eq!(dj.upcoming().len(), 10);
        assert_eq!(
            dj.visible_recent(settings.recent_count)
                .into_iter()
                .map(|e| e.track_id)
                .collect::<Vec<_>>(),
            vec![first]
        );

        let stepped_back = dj.step_previous().expect("previous");
        assert_eq!(stepped_back, first);
        assert_eq!(dj.current().map(|e| e.track_id), Some(first));
        assert_eq!(dj.upcoming()[0].track_id, second);
        assert!(dj.visible_recent(settings.recent_count).is_empty());
        assert_eq!(dj.step_previous(), None);
    }

    #[test]
    fn prefer_higher_rated_biases_selection_toward_five_stars() {
        let mut pool = Vec::new();
        for id in 1..=10 {
            pool.push(ItunesDjCandidate {
                track_id: tid(id),
                rating_stars: 1,
            });
        }
        for id in 11..=20 {
            pool.push(ItunesDjCandidate {
                track_id: tid(id),
                rating_stars: 5,
            });
        }
        let settings = ItunesDjSettings {
            upcoming_count: 10,
            prefer_higher_rated: true,
            ..Default::default()
        };
        let mut five_star_picks = 0usize;
        for seed in 1..=50 {
            let mut dj = ItunesDjQueue::new_with_seed(seed);
            dj.ensure_initialized(&pool, settings);
            five_star_picks += dj
                .upcoming()
                .iter()
                .filter(|e| e.track_id.get() >= 11)
                .count();
        }
        // Con peso 16 vs 1, la mayoría amplia deben ser canciones de 5 estrellas.
        assert!(five_star_picks > 350, "five_star_picks={five_star_picks}");
    }

    #[test]
    fn play_next_add_tracks_move_remove_and_refresh_behave_like_itunes() {
        let pool = candidates(30);
        let settings = ItunesDjSettings {
            upcoming_count: 10,
            ..Default::default()
        };
        let mut dj = ItunesDjQueue::new_with_seed(77);
        dj.ensure_initialized(&pool, settings);

        dj.play_next(&[tid(101), tid(102)], &pool, settings);
        assert_eq!(dj.upcoming()[0].track_id, tid(101));
        assert_eq!(dj.upcoming()[1].track_id, tid(102));
        assert_eq!(dj.upcoming().len(), 10);

        dj.add_tracks(&[tid(103)], &pool, settings);
        assert_eq!(dj.upcoming().last().map(|e| e.track_id), Some(tid(103)));

        let second_id = dj.upcoming()[1].entry_id;
        assert!(dj.move_upcoming_step(second_id, -1));
        assert_eq!(dj.upcoming()[0].track_id, tid(102));

        let tail_id = dj.upcoming().last().expect("tail").entry_id;
        let first_id = dj.upcoming()[0].entry_id;
        assert!(dj.move_upcoming(tail_id, first_id, false));
        assert_eq!(dj.upcoming()[0].track_id, tid(103));

        let removed_id = dj.upcoming()[0].entry_id;
        let len_before = dj.upcoming().len();
        assert!(dj.remove_upcoming(removed_id, &pool, settings));
        assert!(dj.upcoming().len() >= 10 && dj.upcoming().len() <= len_before);

        dj.refresh_upcoming(&pool, settings);
        assert_eq!(dj.upcoming().len(), 10);
        assert!(
            dj.upcoming()
                .iter()
                .all(|e| e.origin == ItunesDjEntryOrigin::Auto)
        );
    }

    #[test]
    fn small_source_avoids_duplicates_and_rotates_after_advancing() {
        let pool = candidates(3);
        let settings = ItunesDjSettings {
            upcoming_count: 10,
            ..Default::default()
        };
        let mut dj = ItunesDjQueue::new_with_seed(9);
        let first = dj
            .start_or_activate_entry(None, &pool, settings)
            .expect("first");
        assert_eq!(dj.upcoming().len(), 2);
        let active: HashSet<TrackId> = std::iter::once(first)
            .chain(dj.upcoming().iter().map(|e| e.track_id))
            .collect();
        assert_eq!(active.len(), 3);

        // Al avanzar, la primera canción vuelve a estar elegible para rellenar upcoming.
        let _second = dj.advance_next(&pool, settings).expect("second");
        assert_eq!(dj.upcoming().len(), 2);
        let active_after: HashSet<TrackId> = dj
            .current()
            .into_iter()
            .chain(dj.upcoming().iter().copied())
            .map(|e| e.track_id)
            .collect();
        assert_eq!(active_after.len(), 3);
    }

    #[test]
    fn shrinking_upcoming_count_preserves_manual_entries() {
        let pool = candidates(30);
        let mut settings = ItunesDjSettings {
            upcoming_count: 15,
            ..Default::default()
        };
        let mut dj = ItunesDjQueue::new_with_seed(55);
        dj.ensure_initialized(&pool, settings);
        dj.play_next(&[tid(201), tid(202)], &pool, settings);

        let prev = settings;
        settings.upcoming_count = 10;
        dj.apply_settings_change(prev, settings, &pool);

        assert_eq!(dj.upcoming().len(), 10);
        assert!(dj.upcoming().iter().any(|e| e.track_id == tid(201)));
        assert!(dj.upcoming().iter().any(|e| e.track_id == tid(202)));
    }
}
