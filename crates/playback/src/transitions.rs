// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: dos pipelines solo mientras se cruzan las canciones.
use super::*;
use sustain_domain::equalizer::EqualizerCurve;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransitionMode {
    Gapless,
    Crossfade(Duration),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub source: PlaybackSource,
    pub start: Duration,
    pub stop: Option<Duration>,
    pub gain: f64,
    pub equalizer: EqualizerCurve,
    pub mode: TransitionMode,
}

struct Fade {
    outgoing: Rc<GStreamerPlaybackService>,
    duration: Duration,
    start: Duration,
    announced: bool,
}

struct Transport {
    visualizer: bool,
    active: Rc<GStreamerPlaybackService>,
    next: Option<Transition>,
    fade: Option<Fade>,
    volume: VolumePercent,
    callback: Option<SharedPlaybackEventCallback>,
    timer: Option<glib::SourceId>,
}

pub struct SeamlessPlaybackService(Rc<RefCell<Transport>>);

impl SeamlessPlaybackService {
    pub fn new() -> PlaybackResult<Self> {
        let active = Rc::new(GStreamerPlaybackService::new()?);
        let service = Self(Rc::new(RefCell::new(Transport {
            visualizer: false,
            active: active.clone(),
            next: None,
            fade: None,
            volume: VolumePercent::default(),
            callback: None,
            timer: None,
        })));
        service.wire(&active);
        Ok(service)
    }

    fn wire(&self, pipeline: &Rc<GStreamerPlaybackService>) {
        let weak = Rc::downgrade(&self.0);
        let sender = Rc::downgrade(pipeline);
        pipeline.set_on_event(Box::new(move |event| {
            let (Some(inner), Some(sender)) = (weak.upgrade(), sender.upgrade()) else {
                return;
            };
            let callback = {
                let mut t = inner.borrow_mut();
                if !Rc::ptr_eq(&t.active, &sender) {
                    // El EOS o error de la cola saliente no avanza otra vez.
                    if matches!(event, PlaybackEvent::PauseRequested) {
                        t.callback.clone()
                    } else {
                        None
                    }
                } else {
                    if matches!(event, PlaybackEvent::TransitionStarted(_))
                        && let Some(plan) = t.next.take()
                    {
                        let _ = sender.set_track_gain(plan.gain);
                        let _ = sender.set_equalizer(&plan.equalizer);
                        let _ = sender.set_playback_range(plan.start, plan.stop);
                        sender.range.borrow_mut().take();
                        if !plan.start.is_zero() || plan.stop.is_some() {
                            let _ = sender.seek(plan.start);
                            sender
                                .transition_ready
                                .store(true, std::sync::atomic::Ordering::Release);
                        }
                    }
                    if matches!(
                        event,
                        PlaybackEvent::TrackEnded | PlaybackEvent::FatalError(_)
                    ) {
                        if let Some(fade) = t.fade.take() {
                            let _ = fade.outgoing.stop();
                        }
                        if let Some(timer) = t.timer.take() {
                            timer.remove();
                        }
                        t.next = None;
                        sender.playbin.set_property("volume", t.volume.as_scalar());
                    }
                    t.callback.clone()
                }
            };
            if let Some(callback) = callback {
                callback(event);
            }
        }));
    }

    fn active(&self) -> Rc<GStreamerPlaybackService> {
        self.0.borrow().active.clone()
    }

    fn cancel(&self) {
        if self.active().sleeping.borrow().is_some() {
            return;
        }
        let mut t = self.0.borrow_mut();
        if let Some(timer) = t.timer.take() {
            timer.remove();
        }
        if let Some(fade) = t.fade.take() {
            let _ = fade.outgoing.stop();
        }
        t.next = None;
        *t.active
            .gapless
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (None, None);
        t.active
            .playbin
            .set_property("volume", t.volume.as_scalar());
    }

    fn start_timer(&self) {
        if self.0.borrow().timer.is_some() {
            return;
        }
        let weak = Rc::downgrade(&self.0);
        let timer = glib::timeout_add_local(Duration::from_millis(25), move || {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let service = SeamlessPlaybackService(inner.clone());
            let event = service.advance();
            let callback = inner.borrow().callback.clone();
            if let (Some(event), Some(callback)) = (event, callback) {
                callback(event);
            }
            let mut t = inner.borrow_mut();
            if t.fade.is_none()
                && t.next
                    .as_ref()
                    .is_none_or(|p| p.mode == TransitionMode::Gapless)
            {
                t.timer = None;
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        self.0.borrow_mut().timer = Some(timer);
    }

    fn advance(&self) -> Option<PlaybackEvent> {
        let mut t = self.0.borrow_mut();
        let PlaybackState::Playing { position, .. } = t.active.state() else {
            return None;
        };
        if t.fade.is_none() {
            let plan = t.next.as_ref()?;
            let TransitionMode::Crossfade(duration) = plan.mode else {
                return None;
            };
            let end = t.active.stop_position.borrow().or_else(|| {
                t.active
                    .playbin
                    .query_duration::<gst::ClockTime>()
                    .map(duration_from_clock_time)
            })?;
            if end.saturating_sub(position) > duration {
                return None;
            }
            let duration = duration.min(end.saturating_sub(position));
            if duration.is_zero() {
                return None;
            }
            let plan = t.next.take()?;
            // Construcción perezosa: ningún decoder/sink extra fuera del fundido.
            let incoming = match GStreamerPlaybackService::new() {
                Ok(p) => Rc::new(p),
                Err(_) => return None,
            };
            if incoming.set_visualizer(t.visualizer).is_err() {
                return None;
            }
            let prepared = incoming
                .set_track_gain(plan.gain)
                .and_then(|()| incoming.set_equalizer(&plan.equalizer))
                .and_then(|()| incoming.set_playback_range(plan.start, plan.stop));
            incoming.playbin.set_property("volume", 0.0f64);
            #[cfg(test)]
            if t.active
                .playbin
                .property::<Option<gst::Element>>("audio-sink")
                .and_then(|sink| sink.factory())
                .is_some_and(|f| f.name() == "fakesink")
            {
                incoming.playbin.set_property(
                    "audio-sink",
                    gst::ElementFactory::make("fakesink")
                        .property("sync", true)
                        .build()
                        .ok()?,
                );
            }
            #[cfg(test)]
            let configure_sink = false;
            #[cfg(not(test))]
            let configure_sink = true;
            if prepared
                .and_then(|()| incoming.start_track(plan.source, configure_sink))
                .is_err()
            {
                return None;
            }
            let outgoing = std::mem::replace(&mut t.active, incoming.clone());
            let _ = outgoing.set_visualizer(false);
            t.fade = Some(Fade {
                outgoing,
                duration,
                start: plan.start,
                announced: false,
            });
            drop(t);
            self.wire(&incoming);
            return None;
        }
        let volume = t.volume.as_scalar();
        let active = t.active.clone();
        let fade = t.fade.as_mut()?;
        let elapsed = position.saturating_sub(fade.start);
        let progress = (elapsed.as_secs_f64() / fade.duration.as_secs_f64()).clamp(0.0, 1.0);
        let (out_gain, in_gain) = equal_power(progress);
        fade.outgoing
            .playbin
            .set_property("volume", volume * out_gain);
        active.playbin.set_property("volume", volume * in_gain);
        let event = if !fade.announced {
            fade.announced = true;
            active
                .state()
                .playable()
                .map(PlaybackEvent::TransitionStarted)
        } else {
            None
        };
        if progress >= 1.0
            && let Some(fade) = t.fade.take()
        {
            let _ = fade.outgoing.stop();
        }
        event
    }
}

fn equal_power(progress: f64) -> (f64, f64) {
    let angle = progress * std::f64::consts::FRAC_PI_2;
    (angle.cos(), angle.sin())
}

impl PlaybackService for SeamlessPlaybackService {
    fn prepare_for_sleep(&self) -> PlaybackResult<()> {
        {
            let mut t = self.0.borrow_mut();
            if let Some(mut fade) = t.fade.take() {
                if !fade.announced {
                    // Sustain300e: la pista entrante aún no pertenece a la cola visible.
                    std::mem::swap(&mut t.active, &mut fade.outgoing);
                    fade.announced = true;
                }
                t.fade = Some(fade);
            }
        }
        // Sustain300e: las dos salidas de un crossfade se liberan fuera de GTK.
        if let Some(fade) = &self.0.borrow().fade {
            fade.outgoing.prepare_for_sleep()?;
        }
        self.active().prepare_for_sleep()?;
        let mut t = self.0.borrow_mut();
        if let Some(timer) = t.timer.take() {
            timer.remove();
        }
        Ok(())
    }

    fn sleep_ready(&self) -> bool {
        let t = self.0.borrow();
        t.active.sleep_ready()
            && t.fade
                .as_ref()
                .is_none_or(|fade| fade.outgoing.sleep_ready())
    }

    fn resume_after_sleep(&self) -> PlaybackResult<bool> {
        if !self.sleep_ready() {
            return Ok(false);
        }
        // La cola saliente ya está en NULL; no debe volver a sonar tras despertar.
        self.0.borrow_mut().fade.take();
        let restored = self.active().resume_after_sleep()?;
        if restored {
            self.cancel();
            self.active().set_visualizer(self.0.borrow().visualizer)?;
        }
        Ok(restored)
    }
    fn set_visualizer(&self, enabled: bool) -> PlaybackResult<()> {
        let mut t = self.0.borrow_mut();
        t.active.set_visualizer(enabled)?;
        if let Some(fade) = &t.fade {
            fade.outgoing.set_visualizer(false)?;
        }
        t.visualizer = enabled;
        Ok(())
    }
    fn spectrum(&self) -> Option<SpectrumFrame> {
        self.active().spectrum()
    }
    fn prepare_transition(&self, next: Option<Transition>) -> PlaybackResult<()> {
        self.active().ensure_awake()?;
        let mut t = self.0.borrow_mut();
        if t.fade.is_some() {
            return Ok(());
        }
        if t.next == next {
            return Ok(());
        }
        let gapless = next
            .as_ref()
            .filter(|p| p.mode == TransitionMode::Gapless)
            .cloned();
        t.active
            .gapless
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0 = gapless;
        let needs_timer = next
            .as_ref()
            .is_some_and(|p| matches!(p.mode, TransitionMode::Crossfade(_)));
        t.next = next;
        if !needs_timer && let Some(timer) = t.timer.take() {
            timer.remove();
        }
        drop(t);
        if needs_timer {
            self.start_timer();
        }
        Ok(())
    }
    fn set_rate(&self, rate: f64) -> PlaybackResult<()> {
        self.active().set_rate(rate)
    }
    fn set_playback_range(&self, start: Duration, stop: Option<Duration>) -> PlaybackResult<()> {
        self.active().set_playback_range(start, stop)
    }
    fn set_track_gain(&self, gain: f64) -> PlaybackResult<()> {
        self.active().set_track_gain(gain)
    }
    fn set_equalizer(&self, curve: &EqualizerCurve) -> PlaybackResult<()> {
        self.active().set_equalizer(curve)
    }
    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
        self.cancel();
        #[cfg(test)]
        let configure_sink = false;
        #[cfg(not(test))]
        let configure_sink = true;
        self.active().start_track(source, configure_sink)
    }
    fn pause(&self) -> PlaybackResult<()> {
        self.active().pause()?;
        let mut t = self.0.borrow_mut();
        if let Some(fade) = &t.fade {
            fade.outgoing.pause()?;
        }
        if let Some(timer) = t.timer.take() {
            timer.remove();
        }
        Ok(())
    }
    fn resume(&self) -> PlaybackResult<()> {
        self.active().resume()?;
        let t = self.0.borrow();
        if let Some(fade) = &t.fade {
            fade.outgoing.resume()?;
        }
        let needs_timer = t.fade.is_some()
            || t.next
                .as_ref()
                .is_some_and(|p| matches!(p.mode, TransitionMode::Crossfade(_)));
        drop(t);
        if needs_timer {
            self.start_timer();
        }
        Ok(())
    }
    fn stop(&self) -> PlaybackResult<()> {
        self.cancel();
        self.active().stop()
    }
    fn seek(&self, position: Duration) -> PlaybackResult<()> {
        self.cancel();
        self.active().seek(position)
    }
    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
        self.active().ensure_awake()?;
        let mut t = self.0.borrow_mut();
        t.volume = volume;
        if let Some(fade) = &t.fade {
            let position = t.active.current_position().unwrap_or(fade.start);
            let progress = (position.saturating_sub(fade.start).as_secs_f64()
                / fade.duration.as_secs_f64())
            .clamp(0.0, 1.0);
            let (out_gain, in_gain) = if fade.announced {
                equal_power(progress)
            } else {
                (1.0, 0.0)
            };
            fade.outgoing
                .playbin
                .set_property("volume", volume.as_scalar() * out_gain);
            t.active
                .playbin
                .set_property("volume", volume.as_scalar() * in_gain);
            Ok(())
        } else {
            t.active.set_volume(volume)
        }
    }
    fn volume(&self) -> VolumePercent {
        self.0.borrow().volume
    }
    fn state(&self) -> PlaybackState {
        let t = self.0.borrow();
        if let Some(fade) = &t.fade
            && !fade.announced
        {
            return fade.outgoing.state();
        }
        t.active.state()
    }
    fn set_on_event(&self, callback: PlaybackEventCallback) {
        self.0.borrow_mut().callback = Some(Rc::from(callback));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Instant};

    static CONTEXT: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn pump(duration: Duration) {
        let context = glib::MainContext::ref_thread_default();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn synthetic_audio() -> std::path::PathBuf {
        synthetic_audio_with_buffers(100)
    }

    fn synthetic_audio_with_buffers(buffers: u32) -> std::path::PathBuf {
        gst::init().expect("GStreamer");
        let path = std::env::temp_dir().join(format!(
            "sustain-fundido-{}-{}.wav",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("hora")
                .as_nanos()
        ));
        let pipeline = gst::parse::launch(&format!(
            "audiotestsrc num-buffers={buffers} samplesperbuffer=441 ! audio/x-raw,rate=44100 ! wavenc ! filesink location={}", path.display()
        )).expect("audio sintético");
        pipeline.set_state(gst::State::Playing).expect("generar");
        let message = pipeline
            .bus()
            .expect("bus")
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(4),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .expect("fin");
        pipeline.set_state(gst::State::Null).expect("cerrar");
        assert!(
            matches!(message.view(), gst::MessageView::Eos(_)),
            "{message:?}"
        );
        path
    }

    fn source(id: i64, path: &std::path::Path) -> PlaybackSource {
        PlaybackSource::file(sustain_domain::TrackId::new(id).expect("id").into(), path)
    }

    fn plan(path: &std::path::Path, mode: TransitionMode) -> Transition {
        Transition {
            source: source(2, path),
            start: Duration::ZERO,
            stop: None,
            gain: 0.6,
            equalizer: EqualizerCurve::default(),
            mode,
        }
    }

    fn fake_service() -> SeamlessPlaybackService {
        let service = SeamlessPlaybackService::new().expect("backend");
        service.active().playbin.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()
                .expect("sink"),
        );
        service
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !condition() {
            assert!(Instant::now() < deadline, "audio no completó la operación");
            pump(Duration::from_millis(2));
        }
    }

    #[test]
    fn sleep_restores_position_settings_and_pause_without_advancing_queue() {
        let _guard = CONTEXT.lock().expect("contexto serial");
        glib::MainContext::default()
            .with_thread_default(|| {
                let path = synthetic_audio_with_buffers(800);
                let service = fake_service();
                let events = Rc::new(RefCell::new(Vec::new()));
                let observed = events.clone();
                service.set_on_event(Box::new(move |event| observed.borrow_mut().push(event)));
                service
                    .set_volume(VolumePercent::new(37).expect("volumen"))
                    .expect("volumen");
                service.set_rate(1.25).expect("velocidad");
                service
                    .set_playback_range(Duration::from_secs(2), Some(Duration::from_secs(7)))
                    .expect("rango");
                service
                    .play_track(source(1, &path))
                    .expect("pista sintética");
                wait_until(|| matches!(service.state(), PlaybackState::Playing { .. }));
                for paused in [false, true] {
                    if paused {
                        service.pause().expect("pausa manual");
                    }
                    let position = service.active().current_position().expect("posición");
                    let old_sink = service
                        .active()
                        .playbin
                        .property::<gst::Element>("audio-sink");
                    service.prepare_for_sleep().expect("dormir");
                    service.prepare_for_sleep().expect("señal duplicada");
                    assert!(matches!(service.state(), PlaybackState::Paused { .. }));
                    assert!(
                        service.seek(Duration::ZERO).is_err(),
                        "no usar pipeline del trabajador"
                    );
                    wait_until(|| service.sleep_ready());
                    wait_until(|| service.resume_after_sleep().expect("recuperación"));
                    let active = service.active();
                    assert_ne!(
                        active.playbin.property::<gst::Element>("audio-sink"),
                        old_sink
                    );
                    assert_eq!(active.rate.get(), 1.25);
                    assert_eq!(*active.stop_position.borrow(), Some(Duration::from_secs(7)));
                    assert_eq!(service.volume(), VolumePercent::new(37).expect("volumen"));
                    let actual = service.state();
                    assert_eq!(
                        matches!(actual, PlaybackState::Paused { .. }),
                        paused,
                        "intención de reproducción perdida: {actual:?}"
                    );
                    assert_eq!(
                        matches!(actual, PlaybackState::Playing { .. }),
                        !paused,
                        "intención de reproducción perdida: {actual:?}"
                    );
                    if let PlaybackState::Playing {
                        track_id,
                        position: restored,
                    } = actual
                    {
                        assert_eq!(track_id, source(1, &path).track_id);
                        assert!(restored.abs_diff(position) < Duration::from_millis(500));
                    } else if let PlaybackState::Paused {
                        track_id,
                        position: restored,
                    } = actual
                    {
                        assert_eq!(track_id, source(1, &path).track_id);
                        assert!(restored.abs_diff(position) < Duration::from_millis(100));
                    }
                }
                assert!(!events.borrow().iter().any(|event| matches!(
                    event,
                    PlaybackEvent::TrackEnded
                        | PlaybackEvent::TransitionStarted(_)
                        | PlaybackEvent::FatalError(_)
                )));
                // La tapa vuelve a cerrarse antes de completar la recuperación anterior.
                service.prepare_for_sleep().expect("nuevo sueño");
                wait_until(|| service.sleep_ready());
                assert!(!service.resume_after_sleep().expect("iniciar recuperación"));
                service
                    .prepare_for_sleep()
                    .expect("dormir durante recuperación");
                wait_until(|| service.sleep_ready());
                wait_until(|| service.resume_after_sleep().expect("segundo despertar"));
                assert!(matches!(service.state(), PlaybackState::Paused { .. }));
                // Dormir durante el preroll del crossfade conserva la pista aún visible.
                service.resume().expect("reanudar pausa manual");
                service
                    .prepare_transition(Some(plan(
                        &path,
                        TransitionMode::Crossfade(Duration::from_secs(6)),
                    )))
                    .expect("fundido");
                let _ = service.advance();
                assert!(
                    service
                        .0
                        .borrow()
                        .fade
                        .as_ref()
                        .is_some_and(|fade| !fade.announced)
                );
                service.prepare_for_sleep().expect("dormir durante fundido");
                wait_until(|| service.sleep_ready());
                wait_until(|| service.resume_after_sleep().expect("recuperar fundido"));
                assert_eq!(service.state().playable(), Some(source(1, &path).track_id));
                assert!(service.0.borrow().fade.is_none());
                service.stop().expect("detener");
                service.prepare_for_sleep().expect("dormir detenido");
                wait_until(|| service.sleep_ready());
                assert!(service.resume_after_sleep().expect("seguir detenido"));
                assert_eq!(service.state(), PlaybackState::Stopped);
                std::fs::remove_file(path).expect("limpiar audio sintético");
            })
            .expect("contexto");
    }

    #[test]
    fn fundido_sintetico_pausa_salto_y_liberacion() {
        let _guard = CONTEXT.lock().expect("contexto serial");
        glib::MainContext::default()
            .with_thread_default(|| {
                let path = synthetic_audio();
                let service = fake_service();
                service.set_visualizer(true).expect("visualizador");
                let changes = Rc::new(Cell::new(0));
                let observed = changes.clone();
                service.set_on_event(Box::new(move |event| {
                    if matches!(event, PlaybackEvent::TransitionStarted(_)) {
                        observed.set(observed.get() + 1);
                    }
                    assert!(!matches!(event, PlaybackEvent::FatalError(_)), "{event:?}");
                }));
                service
                    .active()
                    .start_track(source(1, &path), false)
                    .expect("inicio");
                service
                    .prepare_transition(Some(plan(
                        &path,
                        TransitionMode::Crossfade(Duration::from_millis(500)),
                    )))
                    .expect("preparar");
                pump(Duration::from_millis(700));
                assert!(
                    service.0.borrow().fade.is_some(),
                    "dos pipelines durante el fundido: estado={:?}, posición={:?}, duración={:?}, siguiente={:?}", service.state(), service.active().current_position(), service.active().playbin.query_duration::<gst::ClockTime>(), service.0.borrow().next
                );
                assert_eq!(changes.get(), 1);
                assert!(service.active().visualizer.enabled.get());
                assert!(
                    !service
                        .0
                        .borrow()
                        .fade
                        .as_ref()
                        .expect("fundido")
                        .outgoing
                        .visualizer
                        .enabled
                        .get()
                );
                service.set_visualizer(false).expect("cerrar visualizador");
                assert!(!service.active().visualizer.enabled.get());
                assert!((service.active().track_gain.property::<f64>("volume") - 0.6).abs() < 1e-6);
                service.pause().expect("pausar ambas");
                let position = service.active().current_position().unwrap_or_default();
                pump(Duration::from_millis(120));
                assert!(service.0.borrow().timer.is_none());
                assert_eq!(
                    service.active().current_position().unwrap_or_default(),
                    position
                );
                service.resume().expect("continuar");
                pump(Duration::from_millis(500));
                assert!(service.0.borrow().fade.is_none(), "liberar saliente");
                assert!(service.0.borrow().timer.is_none());
                assert_eq!(changes.get(), 1);
                service.stop().expect("parar");
                service
                    .active()
                    .start_track(source(1, &path), false)
                    .expect("reiniciar");
                service
                    .prepare_transition(Some(plan(
                        &path,
                        TransitionMode::Crossfade(Duration::from_millis(500)),
                    )))
                    .expect("preparar");
                pump(Duration::from_millis(650));
                assert!(service.0.borrow().fade.is_some());
                service.play_track(source(3, &path)).expect("salto manual");
                assert!(service.0.borrow().fade.is_none());
                assert!(service.0.borrow().next.is_none());
                service.stop().expect("parar");
                assert!(service.0.borrow().timer.is_none(), "sin trabajo en reposo");
                std::fs::remove_file(path).expect("limpiar");
            })
            .expect("contexto");
    }

    #[test]
    fn album_sintetico_gapless_reutiliza_pipeline() {
        let _guard = CONTEXT.lock().expect("contexto serial");
        glib::MainContext::default()
            .with_thread_default(|| {
                let path = synthetic_audio();
                let service = fake_service();
                let pipeline = service.active();
                let events = Rc::new(RefCell::new(Vec::new()));
                let observed = events.clone();
                service.set_on_event(Box::new(move |event| {
                    if !matches!(event, PlaybackEvent::Started(_)) {
                        observed.borrow_mut().push(event);
                    }
                }));
                service
                    .active()
                    .start_track(source(1, &path), false)
                    .expect("inicio");
                service
                    .prepare_transition(Some(plan(&path, TransitionMode::Gapless)))
                    .expect("preparar");
                pump(Duration::from_millis(250));
                assert!(
                    events.borrow().is_empty(),
                    "no adelantar metadatos al preroll"
                );
                pump(Duration::from_secs(1));
                assert!(Rc::ptr_eq(&pipeline, &service.active()));
                assert!(service.0.borrow().timer.is_none());
                assert!(service.0.borrow().fade.is_none());
                assert_eq!(service.state().playable(), Some(source(2, &path).track_id));
                assert_eq!(
                    &*events.borrow(),
                    &[PlaybackEvent::TransitionStarted(source(2, &path).track_id)]
                );
                assert!((service.active().track_gain.property::<f64>("volume") - 0.6).abs() < 1e-6);
                service.stop().expect("parar");
                std::fs::remove_file(path).expect("limpiar");
            })
            .expect("contexto");
    }

    #[test]
    fn gapless_sintetico_respeta_recortes() {
        let _guard = CONTEXT.lock().expect("contexto serial");
        glib::MainContext::default()
            .with_thread_default(|| {
                let path = synthetic_audio();
                let service = fake_service();
                let events = Rc::new(RefCell::new(Vec::new()));
                let observed = events.clone();
                service.set_on_event(Box::new(move |event| {
                    if !matches!(event, PlaybackEvent::Started(_)) {
                        observed.borrow_mut().push(event);
                    }
                }));
                service
                    .set_playback_range(
                        Duration::from_millis(100),
                        Some(Duration::from_millis(700)),
                    )
                    .expect("recorte saliente");
                service
                    .active()
                    .start_track(source(1, &path), false)
                    .expect("inicio");
                let mut next = plan(&path, TransitionMode::Gapless);
                next.start = Duration::from_millis(200);
                next.stop = Some(Duration::from_millis(800));
                service.prepare_transition(Some(next)).expect("preparar");
                pump(Duration::from_millis(850));
                assert_eq!(
                    service.state().playable(),
                    Some(source(2, &path).track_id),
                    "{:?}",
                    events.borrow()
                );
                let position = service.active().current_position().expect("posición");
                assert!(
                    (Duration::from_millis(200)..Duration::from_millis(800)).contains(&position),
                    "{position:?}"
                );
                assert_eq!(
                    &*events.borrow(),
                    &[PlaybackEvent::TransitionStarted(source(2, &path).track_id)]
                );
                service.stop().expect("parar");
                std::fs::remove_file(path).expect("limpiar");
            })
            .expect("contexto");
    }

    #[test]
    #[ignore = "Medición de CPU aislada: ejecutar con --ignored --nocapture"]
    fn medir_cpu_reposo_pista_y_fundido() {
        fn ticks() -> u64 {
            let stat = std::fs::read_to_string("/proc/self/stat").expect("CPU del proceso");
            let fields: Vec<_> = stat
                .rsplit_once(") ")
                .expect("comm")
                .1
                .split_whitespace()
                .collect();
            fields[11].parse::<u64>().expect("utime") + fields[12].parse::<u64>().expect("stime")
        }
        fn measure(seconds: f64, hz: f64) -> f64 {
            let start = ticks();
            let elapsed = Instant::now();
            pump(Duration::from_secs_f64(seconds));
            100.0 * (ticks() - start) as f64 / hz / elapsed.elapsed().as_secs_f64()
        }
        let _guard = CONTEXT.lock().expect("contexto serial");
        glib::MainContext::default().with_thread_default(|| {
            let hz = std::process::Command::new("getconf").arg("CLK_TCK").output().expect("getconf");
            let hz = std::str::from_utf8(&hz.stdout).expect("texto").trim().parse::<f64>().expect("Hz");
            let path = synthetic_audio();
            let baseline = GStreamerPlaybackService::new().expect("backend de referencia");
            pump(Duration::from_millis(100));
            let baseline_cpu = measure(1.0, hz);
            drop(baseline);
            let service = fake_service();
            pump(Duration::from_millis(100));
            let idle = measure(1.0, hz);
            assert!(service.0.borrow().timer.is_none());
            service.active().start_track(source(1, &path), false).expect("inicio");
            pump(Duration::from_millis(100));
            let single = measure(0.25, hz);
            service.prepare_transition(Some(plan(&path, TransitionMode::Crossfade(Duration::from_millis(500))))).expect("preparar");
            pump(Duration::from_millis(250));
            assert!(service.0.borrow().fade.is_some());
            let fade = measure(0.3, hz);
            service.stop().expect("parar");
            let stopped = measure(1.0, hz);
            assert!(service.0.borrow().timer.is_none());
            eprintln!("CPU (% de un núcleo; WAV sintético + fakesink, WSL/chroot): referencia en reposo={baseline_cpu:.2}; reposo={idle:.2}; una pista={single:.2}; fundido={fade:.2}; detenido={stopped:.2}");
            std::fs::remove_file(path).expect("limpiar");
        }).expect("contexto");
    }
    #[test]
    fn potencia_constante_en_toda_la_curva() {
        for step in 0..=100 {
            let (a, b) = equal_power(f64::from(step) / 100.0);
            assert!((a * a + b * b - 1.0).abs() < 1e-12);
        }
        assert_eq!(equal_power(0.0), (1.0, 0.0));
        assert!(equal_power(1.0).0.abs() < 1e-12);
    }
}
