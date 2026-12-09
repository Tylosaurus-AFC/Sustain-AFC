// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

#![forbid(unsafe_code)]

use std::{cell::RefCell, rc::Rc, time::Duration};

use gst::glib;
use gst::prelude::*;
use gstreamer as gst;
pub use sustain_domain::{
    PlaybackCommand, PlaybackLocation, PlaybackSource, PlaybackState, VolumePercent,
};

mod transitions;
mod visualizer;
pub use transitions::{SeamlessPlaybackService, Transition, TransitionMode};
pub use visualizer::{SPECTRUM_BANDS, SpectrumFrame};

pub type PlaybackResult<T> = Result<T, PlaybackError>;

const APPLICATION_ID: &str = sustain_domain::identity::APP_ID;
const APPLICATION_NAME: &str = sustain_domain::identity::APP_NAME;
const PULSE_SINK_FACTORY: &str = "pulsesink";
const PULSE_STREAM_PROPERTIES_NAME: &str = "props";

/// A fatal asynchronous backend failure reported after a play request was
/// accepted, such as a decoder error discovered during preroll.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaybackBackendError {
    pub track_id: Option<sustain_domain::PlayableId>,
    pub message: String,
}

/// An asynchronous notification from the playback backend, delivered to the
/// single event sink registered with [`PlaybackService::set_on_event`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlaybackEvent {
    /// The current track finished naturally (end-of-stream). Not emitted for
    /// manual stops, pauses, seeks, or `play_track` replacements — only when
    /// the audio runs to its end.
    TrackEnded,
    // Sustain300e: la siguiente pista ya suena; no volver a cargarla.
    TransitionStarted(sustain_domain::PlayableId),
    // Sustain300e: la pista cargada empezó a sonar (Loading -> Playing). Sin
    // este aviso MPRIS se quedaba en Loading con Position congelada en 0 y
    // las letras del notch salían desfasadas.
    Started(sustain_domain::PlayableId),
    /// A fatal backend failure surfaced after a play request was accepted,
    /// such as a decoder error discovered during preroll.
    FatalError(PlaybackBackendError),
    /// The sound server asked the player to pause: the output device the
    /// stream played to went away (headphones disconnected), or a stream
    /// with priority claimed the device. The backend does not pause on
    /// its own; the receiver decides, so the pause goes through the same
    /// path as the user's.
    PauseRequested,
}

pub type PlaybackEventCallback = Box<dyn Fn(PlaybackEvent)>;
type SharedPlaybackEventCallback = Rc<dyn Fn(PlaybackEvent)>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlaybackError {
    BackendUnavailable,
    MissingSourcePath,
    PlaybackFailed,
    SourceUriFailed,
}

pub trait PlaybackService {
    // Sustain300e: los backends de red entregan eventos fuera de state().
    fn poll_events(&self) {}
    fn output_disconnected(&self) -> bool {
        false
    }
    // Sustain300e: posición e intención para cambiar de salida incluso durante Loading.
    fn handoff_state(&self) -> PlaybackState {
        self.state()
    }
    // Sustain300e: la liberación del dispositivo nunca espera en el hilo GTK.
    fn prepare_for_sleep(&self) -> PlaybackResult<()> {
        Ok(())
    }
    fn sleep_ready(&self) -> bool {
        true
    }
    fn resume_after_sleep(&self) -> PlaybackResult<bool> {
        Ok(true)
    }
    // Sustain300e: análisis opcional; el cuadro no acumula mensajes atrasados.
    fn set_visualizer(&self, _enabled: bool) -> PlaybackResult<()> {
        Ok(())
    }
    fn spectrum(&self) -> Option<SpectrumFrame> {
        None
    }
    // Sustain300e: velocidad positiva con conservación del tono mediante scaletempo.
    fn set_rate(&self, rate: f64) -> PlaybackResult<()> {
        if [0.75, 1.0, 1.25, 1.5, 2.0].contains(&rate) {
            Ok(())
        } else {
            Err(PlaybackError::PlaybackFailed)
        }
    }
    fn prepare_transition(&self, _next: Option<Transition>) -> PlaybackResult<()> {
        Ok(())
    }
    // Sustain300e: rango de la siguiente pista, aplicado después del preroll.
    fn set_playback_range(&self, _start: Duration, _stop: Option<Duration>) -> PlaybackResult<()> {
        Ok(())
    }
    fn set_track_gain(&self, _gain: f64) -> PlaybackResult<()> {
        Ok(())
    }

    // Sustain300e: predeterminado neutro para backends sin procesamiento.
    fn set_equalizer(
        &self,
        _curve: &sustain_domain::equalizer::EqualizerCurve,
    ) -> PlaybackResult<()> {
        Ok(())
    }

    // Sustain300e: metadatos y carátula opcionales para salidas remotas (Google Cast).
    fn set_track_metadata(
        &self,
        _title: Option<&str>,
        _artist: Option<&str>,
        _album: Option<&str>,
        _artwork: Option<(&[u8], &str)>,
    ) {
    }

    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()>;
    fn pause(&self) -> PlaybackResult<()>;
    fn resume(&self) -> PlaybackResult<()>;
    fn stop(&self) -> PlaybackResult<()>;
    fn seek(&self, position: Duration) -> PlaybackResult<()>;
    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()>;
    fn volume(&self) -> VolumePercent;
    fn state(&self) -> PlaybackState;
    fn set_on_event(&self, callback: PlaybackEventCallback);
}

#[derive(Default)]
pub struct NullPlaybackService {
    initial_position: RefCell<Duration>,
    state: RefCell<PlaybackState>,
    volume: RefCell<VolumePercent>,
    on_event: RefCell<Option<PlaybackEventCallback>>,
}

impl NullPlaybackService {
    pub fn new() -> Self {
        Self::default()
    }
}

impl PlaybackService for NullPlaybackService {
    fn set_playback_range(&self, start: Duration, _stop: Option<Duration>) -> PlaybackResult<()> {
        self.initial_position.replace(start);
        Ok(())
    }

    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
        source_uri(&source.location)?;

        self.state.replace(PlaybackState::Playing {
            track_id: source.track_id,
            position: *self.initial_position.borrow(),
        });
        Ok(())
    }

    fn pause(&self) -> PlaybackResult<()> {
        let current = self.state();
        if let PlaybackState::Playing { track_id, position } = current {
            self.state
                .replace(PlaybackState::Paused { track_id, position });
        }
        Ok(())
    }

    fn resume(&self) -> PlaybackResult<()> {
        let current = self.state();
        if let PlaybackState::Paused { track_id, position } = current {
            self.state
                .replace(PlaybackState::Playing { track_id, position });
        }
        Ok(())
    }

    fn stop(&self) -> PlaybackResult<()> {
        self.state.replace(PlaybackState::Stopped);
        Ok(())
    }

    fn seek(&self, position: Duration) -> PlaybackResult<()> {
        let next = match self.state() {
            PlaybackState::Playing { track_id, .. } => {
                PlaybackState::Playing { track_id, position }
            }
            PlaybackState::Paused { track_id, .. } => PlaybackState::Paused { track_id, position },
            other => other,
        };
        self.state.replace(next);
        Ok(())
    }

    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
        self.volume.replace(volume);
        Ok(())
    }

    fn volume(&self) -> VolumePercent {
        *self.volume.borrow()
    }

    fn state(&self) -> PlaybackState {
        self.state.borrow().clone()
    }

    fn set_on_event(&self, callback: PlaybackEventCallback) {
        self.on_event.replace(Some(callback));
    }
}

type PlaybackRange = (Duration, Option<Duration>);

// Sustain300e: conserva intención y posición; el trabajador solo posee el elemento Send.
struct SleepState {
    previous: PlaybackState,
    completed: Option<std::sync::mpsc::Receiver<bool>>,
    result: Option<bool>,
    restoring: bool,
}

impl SleepState {
    fn ready(&mut self) -> bool {
        if self.result.is_none() {
            self.result = match self
                .completed
                .as_ref()
                .map(std::sync::mpsc::Receiver::try_recv)
            {
                Some(Ok(result)) => Some(result),
                Some(Err(std::sync::mpsc::TryRecvError::Empty)) => None,
                Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) | None => Some(false),
            };
        }
        self.result.is_some()
    }
}

pub struct GStreamerPlaybackService {
    sleeping: RefCell<Option<SleepState>>,
    audio_busy: Rc<std::cell::Cell<bool>>,
    play_after_preroll: Rc<std::cell::Cell<bool>>,
    pending_sleep_event: Rc<RefCell<Option<PlaybackEvent>>>,

    visualizer: visualizer::Analyzer,
    // Sustain300e: el hilo de streaming solo intercambia URI y metadatos.
    transition_ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    gapless: std::sync::Arc<std::sync::Mutex<(Option<Transition>, Option<Transition>)>>,
    rate: Rc<std::cell::Cell<f64>>,
    range: Rc<RefCell<Option<PlaybackRange>>>,
    stop_position: RefCell<Option<Duration>>,
    track_gain: gst::Element,
    equalizer: gst::Element,
    preamp: gst::Element,
    playbin: gst::Element,
    state: Rc<RefCell<PlaybackState>>,
    volume: RefCell<VolumePercent>,
    on_event: Rc<RefCell<Option<SharedPlaybackEventCallback>>>,
    // Bus watch is removed when the guard drops; keep it alive for the
    // lifetime of the service so EOS messages keep reaching us.
    _bus_watch: gst::bus::BusWatchGuard,
}

impl GStreamerPlaybackService {
    pub fn new() -> PlaybackResult<Self> {
        gst::init().map_err(|_| PlaybackError::BackendUnavailable)?;
        let playbin = gst::ElementFactory::make("playbin")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;

        // Sustain300e: frecuencias exactas de iTunes; nbands permite fijarlas.
        let equalizer = {
            // Sustain300e: el plugin registra GstIirEqualizerBand al crear las bandas.
            // Serializar esta construcción evita el registro duplicado entre hilos.
            static CONSTRUCTION: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _guard = CONSTRUCTION
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            gst::ElementFactory::make("equalizer-nbands")
                .property("num-bands", 10u32)
                .build()
                .map_err(|_| PlaybackError::BackendUnavailable)?
        };
        let child_proxy = equalizer
            .clone()
            .dynamic_cast::<gst::ChildProxy>()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        for (index, frequency) in sustain_domain::equalizer::EQ_FREQUENCIES.iter().enumerate() {
            let band = child_proxy
                .child_by_index(index as u32)
                .ok_or(PlaybackError::BackendUnavailable)?;
            band.set_property("freq", frequency);
        }
        let preamp = gst::ElementFactory::make("volume")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let convert = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let track_gain = gst::ElementFactory::make("volume")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        // Sustain300e: comprime picos antes de convertir a entero; evita clipping con ganancia positiva.
        let limiter = gst::ElementFactory::make("audiodynamic")
            .property_from_str("mode", "compressor")
            .property_from_str("characteristics", "hard-knee")
            .property("threshold", 1.0f32)
            .property("ratio", 0.0f32)
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let output_convert = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        // Sustain300e: flotante para conservar margen antes de la conversión de salida.
        let float_format = gst::ElementFactory::make("capsfilter")
            .property(
                "caps",
                gst::Caps::builder("audio/x-raw")
                    .field("format", "F32LE")
                    .build(),
            )
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let tempo = gst::ElementFactory::make("scaletempo")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let filter = gst::Bin::new();
        let visualizer = visualizer::Analyzer::new(&filter)?;
        filter
            .add_many([
                &convert,
                &float_format,
                &preamp,
                &equalizer,
                &track_gain,
                &limiter,
                &output_convert,
                &tempo,
            ])
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        gst::Element::link_many([
            &convert,
            &float_format,
            &preamp,
            &equalizer,
            &track_gain,
            &limiter,
            &output_convert,
            &tempo,
        ])
        .map_err(|_| PlaybackError::BackendUnavailable)?;
        tempo
            .link(&visualizer.tee)
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        for (element, pad_name) in [(&convert, "sink"), (&visualizer.output, "src")] {
            let pad = element
                .static_pad(pad_name)
                .ok_or(PlaybackError::BackendUnavailable)?;
            let ghost =
                gst::GhostPad::with_target(&pad).map_err(|_| PlaybackError::BackendUnavailable)?;
            filter
                .add_pad(&ghost)
                .map_err(|_| PlaybackError::BackendUnavailable)?;
        }
        playbin.set_property("audio-filter", &filter);
        let state = Rc::new(RefCell::new(PlaybackState::Stopped));
        let on_event: Rc<RefCell<Option<SharedPlaybackEventCallback>>> =
            Rc::new(RefCell::new(None));

        let bus = playbin.bus().ok_or(PlaybackError::BackendUnavailable)?;
        let bus_on_event = on_event.clone();
        let bus_state = state.clone();
        let range = Rc::new(RefCell::new(None::<(Duration, Option<Duration>)>));
        let rate = Rc::new(std::cell::Cell::new(1.0));
        let bus_rate = rate.clone();
        let bus_range = range.clone();
        let play_after_preroll = Rc::new(std::cell::Cell::new(true));
        let bus_play_after_preroll = play_after_preroll.clone();
        let bus_playbin = playbin.clone();
        let audio_busy = Rc::new(std::cell::Cell::new(false));
        let bus_audio_busy = audio_busy.clone();
        let pending_sleep_event = Rc::new(RefCell::new(None));
        let bus_pending_sleep_event = pending_sleep_event.clone();
        let gapless = std::sync::Arc::new(std::sync::Mutex::new((
            None::<Transition>,
            None::<Transition>,
        )));
        let transition_ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let streaming_ready = transition_ready.clone();
        let bus_ready = transition_ready.clone();
        let streaming_next = gapless.clone();
        playbin.connect("about-to-finish", false, move |values| {
            if !streaming_ready.load(std::sync::atomic::Ordering::Acquire) {
                return None;
            }
            let element = values[0].get::<gst::Element>().expect("playbin");
            let mut next = streaming_next.lock().expect("gapless mutex");
            if let Some(plan) = next.0.take()
                && let Ok(uri) = source_uri(&plan.source.location)
            {
                element.set_property("uri", uri);
                next.1 = Some(plan);
            }
            None
        });
        let bus_gapless = gapless.clone();
        let spectrum_frame = visualizer.frame.clone();
        let spectrum_enabled = visualizer.enabled.clone();
        let bus_watch = bus
            .add_watch_local(move |_bus, message| {
                // Sustain300e: NULL -> READY puede desactivar flushing automáticamente.
                // Ningún callback usa el pipeline mientras lo posee el trabajador.
                if bus_audio_busy.get() {
                    // El EOS al recuperar cerca del final no debe perderse ni avanzar dos veces.
                    match message.view() {
                        gst::MessageView::Eos(_) if bus_pending_sleep_event.borrow().is_none() => {
                            bus_pending_sleep_event.replace(Some(PlaybackEvent::TrackEnded));
                        }
                        gst::MessageView::Error(error) => {
                            bus_pending_sleep_event.replace(Some(PlaybackEvent::FatalError(
                                PlaybackBackendError {
                                    track_id: bus_state.borrow().playable(),
                                    message: gst_error_message(error),
                                },
                            )));
                        }
                        _ => {}
                    }
                    return glib::ControlFlow::Continue;
                }
                match message.view() {
                    gst::MessageView::Element(element) if spectrum_enabled.get() => {
                        visualizer::read_message(element, &spectrum_frame)
                    }
                    gst::MessageView::StreamStart(_) => {
                        // Sustain300e: el decoder puede preparar la siguiente URI
                        // antes de que el bus entregue el StreamStart inicial.
                        let started =
                            if matches!(*bus_state.borrow(), PlaybackState::Loading { .. }) {
                                None
                            } else {
                                bus_gapless.lock().expect("gapless mutex").1.take()
                            };
                        if let Some(plan) = started {
                            bus_state.replace(PlaybackState::Playing {
                                track_id: plan.source.track_id,
                                position: plan.start,
                            });
                            let callback = bus_on_event.borrow().clone();
                            if let Some(callback) = callback {
                                callback(PlaybackEvent::TransitionStarted(plan.source.track_id));
                            }
                        }
                    }
                    gst::MessageView::AsyncDone(_) => {
                        let pending = bus_range.borrow_mut().take();
                        if let Some((start, stop)) = pending {
                            let result = bus_playbin.seek(
                                bus_rate.get(),
                                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                                gst::SeekType::Set,
                                clock_time_from_duration(start),
                                if stop.is_some() {
                                    gst::SeekType::Set
                                } else {
                                    gst::SeekType::None
                                },
                                stop.map(clock_time_from_duration),
                            );
                            if result.is_err() {
                                let callback = bus_on_event.borrow().clone();
                                let track_id = bus_state.borrow().playable();
                                let _ = bus_playbin.set_state(gst::State::Null);
                                bus_state.replace(PlaybackState::Stopped);
                                if let Some(callback) = callback {
                                    callback(PlaybackEvent::FatalError(PlaybackBackendError {
                                        track_id,
                                        message: "Could not apply song playback range".into(),
                                    }));
                                }
                            } else {
                                bus_ready.store(true, std::sync::atomic::Ordering::Release);
                                if bus_play_after_preroll.get() {
                                    continue_playing(&bus_playbin);
                                }
                            }
                        }
                    }
                    gst::MessageView::Eos(_) => {
                        let callback = bus_on_event.borrow().clone();
                        if let Some(callback) = callback {
                            callback(PlaybackEvent::TrackEnded);
                        }
                    }
                    gst::MessageView::Error(error) => {
                        let track_id = bus_state.borrow().playable();
                        let backend_error = PlaybackBackendError {
                            track_id,
                            message: gst_error_message(error),
                        };
                        let _ = bus_playbin.set_state(gst::State::Null);
                        bus_state.replace(PlaybackState::Stopped);

                        let callback = bus_on_event.borrow().clone();
                        if let Some(callback) = callback {
                            callback(PlaybackEvent::FatalError(backend_error));
                        }
                    }
                    gst::MessageView::StateChanged(state_changed)
                        if message_source_is_playbin(message, &bus_playbin)
                            && state_changed.current() == gst::State::Playing =>
                    {
                        let loading_track_id = match *bus_state.borrow() {
                            PlaybackState::Loading { track_id } => Some(track_id),
                            _ => None,
                        };
                        if let Some(track_id) = loading_track_id {
                            bus_state.replace(PlaybackState::Playing {
                                track_id,
                                position: Duration::ZERO,
                            });
                            let callback = bus_on_event.borrow().clone();
                            if let Some(callback) = callback {
                                callback(PlaybackEvent::Started(track_id));
                            }
                        }
                    }
                    gst::MessageView::RequestState(_) if is_pause_request(message) => {
                        let callback = bus_on_event.borrow().clone();
                        if let Some(callback) = callback {
                            callback(PlaybackEvent::PauseRequested);
                        }
                    }
                    gst::MessageView::Warning(warning) => {
                        eprintln!(
                            "Sustain: GStreamer warning: {}",
                            gst_warning_message(warning)
                        );
                    }
                    _ => {}
                }
                glib::ControlFlow::Continue
            })
            .map_err(|_| PlaybackError::BackendUnavailable)?;

        Ok(Self {
            sleeping: RefCell::new(None),
            audio_busy,
            pending_sleep_event,
            play_after_preroll,
            visualizer,
            transition_ready,
            gapless,
            range,
            rate,
            stop_position: RefCell::new(None),
            track_gain,
            equalizer,
            preamp,
            playbin,
            state,
            volume: RefCell::new(VolumePercent::default()),
            on_event,
            _bus_watch: bus_watch,
        })
    }
}

impl PlaybackService for GStreamerPlaybackService {
    fn prepare_for_sleep(&self) -> PlaybackResult<()> {
        {
            let mut sleeping = self.sleeping.borrow_mut();
            if let Some(saved) = sleeping.as_mut() {
                if saved.restoring {
                    // La tapa puede cerrarse mientras PipeWire se reconecta.
                    // El nuevo NULL se serializa detrás de esa operación, nunca contra ella.
                    let wait = if saved.result.is_none() {
                        saved.completed.take()
                    } else {
                        None
                    };
                    saved.result = None;
                    saved.restoring = false;
                    saved.completed = Some(stop_pipeline_for_sleep(self.playbin.clone(), wait)?);
                }
                return Ok(());
            }
        }
        let previous = self.state();
        let position = match previous {
            PlaybackState::Playing { position, .. } | PlaybackState::Paused { position, .. } => {
                position
            }
            _ => Duration::ZERO,
        };
        if let Some(track_id) = previous.playable() {
            self.state
                .replace(PlaybackState::Paused { track_id, position });
        }
        self.transition_ready
            .store(false, std::sync::atomic::Ordering::Release);
        self.audio_busy.set(true);
        self.pending_sleep_event.borrow_mut().take();
        let bus = self
            .playbin
            .bus()
            .ok_or(PlaybackError::BackendUnavailable)?;
        bus.set_flushing(true);
        let rx = stop_pipeline_for_sleep(self.playbin.clone(), None).inspect_err(|_| {
            bus.set_flushing(false);
            self.state.replace(previous.clone());
            self.audio_busy.set(false);
            self.transition_ready
                .store(true, std::sync::atomic::Ordering::Release);
        })?;
        self.sleeping.replace(Some(SleepState {
            previous,
            completed: Some(rx),
            result: None,
            restoring: false,
        }));
        Ok(())
    }

    fn sleep_ready(&self) -> bool {
        self.sleeping
            .borrow_mut()
            .as_mut()
            .is_none_or(SleepState::ready)
    }

    fn resume_after_sleep(&self) -> PlaybackResult<bool> {
        if !self.sleep_ready() {
            return Ok(false);
        }
        let mut sleeping = self.sleeping.borrow_mut();
        let Some(saved) = sleeping.as_mut() else {
            return Ok(true);
        };
        if saved.result != Some(true) {
            sleeping.take();
            self.audio_busy.set(false);
            self.state.replace(PlaybackState::Stopped);
            self.playbin
                .bus()
                .ok_or(PlaybackError::BackendUnavailable)?
                .set_flushing(false);
            self.dispatch_sleep_event();
            return Err(PlaybackError::PlaybackFailed);
        }
        if saved.restoring || matches!(saved.previous, PlaybackState::Stopped) {
            let Some(saved) = sleeping.take() else {
                return Ok(true);
            };
            let restored = match saved.previous {
                PlaybackState::Loading { track_id } => PlaybackState::Playing {
                    track_id,
                    position: Duration::ZERO,
                },
                state => state,
            };
            self.state.replace(restored);
            self.audio_busy.set(false);
            self.range.borrow_mut().take();
            self.playbin
                .bus()
                .ok_or(PlaybackError::BackendUnavailable)?
                .set_flushing(false);
            self.transition_ready
                .store(true, std::sync::atomic::Ordering::Release);
            self.dispatch_sleep_event();
            return Ok(true);
        }
        let (position, playing) = match saved.previous {
            PlaybackState::Playing { position, .. } => (position, true),
            PlaybackState::Loading { .. } => (Duration::ZERO, true),
            PlaybackState::Paused { position, .. } => (position, false),
            PlaybackState::Stopped => unreachable!("resuelto antes"),
        };
        let element = self.playbin.clone();
        let stop = *self.stop_position.borrow();
        let rate = self.rate.get();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("sustain-wake-audio".into()).spawn(move || {
            eprintln!("Sustain300e: reanudación: salida nueva, posición={position:?}, reproducir={playing}");
            let result = restore_pipeline(&element, position, stop, rate, playing);
            if !result { let _ = element.set_state(gst::State::Null); }
            eprintln!("Sustain300e: reanudación: pipeline restaurado, éxito={result}");
            let _ = tx.send(result);
        }).map_err(|_| PlaybackError::BackendUnavailable)?;
        saved.completed = Some(rx);
        saved.result = None;
        saved.restoring = true;
        // audio_busy impide callbacks contra el pipeline hasta confirmar el final.
        Ok(false)
    }
    fn set_visualizer(&self, enabled: bool) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.visualizer.set_enabled(enabled)
    }
    fn spectrum(&self) -> Option<SpectrumFrame> {
        self.visualizer.frame.borrow().clone()
    }
    fn set_rate(&self, rate: f64) -> PlaybackResult<()> {
        self.ensure_awake()?;
        if ![0.75, 1.0, 1.25, 1.5, 2.0].contains(&rate) {
            return Err(PlaybackError::PlaybackFailed);
        }
        let previous = self.rate.replace(rate);
        if previous == rate {
            return Ok(());
        }
        match self.state() {
            PlaybackState::Playing { position, .. } | PlaybackState::Paused { position, .. } => {
                if let Err(error) = self.seek(position) {
                    self.rate.set(previous);
                    return Err(error);
                }
            }
            PlaybackState::Loading { .. } => {
                if self.range.borrow().is_none() {
                    self.range
                        .replace(Some((Duration::ZERO, *self.stop_position.borrow())));
                }
            }
            PlaybackState::Stopped => {}
        }
        Ok(())
    }

    fn set_playback_range(&self, start: Duration, stop: Option<Duration>) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.transition_ready.store(
            start == Duration::ZERO && stop.is_none(),
            std::sync::atomic::Ordering::Release,
        );
        self.stop_position.replace(stop);
        self.range.replace(
            (start != Duration::ZERO || stop.is_some() || self.rate.get() != 1.0)
                .then_some((start, stop)),
        );
        Ok(())
    }
    fn set_track_gain(&self, gain: f64) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.track_gain.set_property(
            "volume",
            if gain.is_finite() {
                gain.clamp(0.0, 10.0)
            } else {
                1.0
            },
        );
        Ok(())
    }

    fn set_equalizer(
        &self,
        curve: &sustain_domain::equalizer::EqualizerCurve,
    ) -> PlaybackResult<()> {
        self.ensure_awake()?;
        let curve = curve.clone().normalized();
        self.preamp
            .set_property("volume", 10_f64.powf(f64::from(curve.preamp) / 200.0));
        let proxy = self
            .equalizer
            .clone()
            .dynamic_cast::<gst::ChildProxy>()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        for (index, gain) in curve.bands.iter().enumerate() {
            let band = proxy
                .child_by_index(index as u32)
                .ok_or(PlaybackError::BackendUnavailable)?;
            band.set_property("gain", f64::from(*gain) / 10.0);
        }
        Ok(())
    }

    fn play_track(&self, source: PlaybackSource) -> PlaybackResult<()> {
        self.start_track(source, true)
    }

    fn pause(&self) -> PlaybackResult<()> {
        self.ensure_awake()?;
        let current = self.state();
        let PlaybackState::Playing { track_id, position } = current else {
            return Ok(());
        };
        self.playbin
            .set_state(gst::State::Paused)
            .map_err(|_| PlaybackError::PlaybackFailed)?;
        self.state
            .replace(PlaybackState::Paused { track_id, position });

        Ok(())
    }

    fn resume(&self) -> PlaybackResult<()> {
        self.ensure_awake()?;
        let current = self.state();
        let PlaybackState::Paused { track_id, position } = current else {
            return Ok(());
        };
        self.playbin
            .set_state(gst::State::Playing)
            .map_err(|_| PlaybackError::PlaybackFailed)?;
        self.state
            .replace(PlaybackState::Playing { track_id, position });

        Ok(())
    }

    fn stop(&self) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.playbin
            .set_state(gst::State::Null)
            .map_err(|_| PlaybackError::PlaybackFailed)?;
        self.state.replace(PlaybackState::Stopped);

        Ok(())
    }

    fn seek(&self, position: Duration) -> PlaybackResult<()> {
        self.ensure_awake()?;
        let next = match self.state() {
            PlaybackState::Loading { .. } => {
                self.range
                    .replace(Some((position, *self.stop_position.borrow())));
                return Ok(());
            }
            PlaybackState::Playing { track_id, .. } => {
                PlaybackState::Playing { track_id, position }
            }
            PlaybackState::Paused { track_id, .. } => PlaybackState::Paused { track_id, position },
            PlaybackState::Stopped => {
                return Ok(());
            }
        };
        self.playbin
            .seek(
                self.rate.get(),
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                clock_time_from_duration(position),
                if self.stop_position.borrow().is_some() {
                    gst::SeekType::Set
                } else {
                    gst::SeekType::None
                },
                self.stop_position.borrow().map(clock_time_from_duration),
            )
            .map_err(|_| PlaybackError::PlaybackFailed)?;

        self.state.replace(next);

        Ok(())
    }

    fn set_volume(&self, volume: VolumePercent) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.playbin.set_property("volume", volume.as_scalar());
        self.volume.replace(volume);
        Ok(())
    }

    fn volume(&self) -> VolumePercent {
        *self.volume.borrow()
    }

    fn state(&self) -> PlaybackState {
        if self.sleeping.borrow().is_some() {
            return self.state.borrow().clone();
        }
        match self.state.borrow().clone() {
            PlaybackState::Playing { track_id, position } => PlaybackState::Playing {
                track_id,
                position: self.current_position().unwrap_or(position),
            },
            PlaybackState::Paused { track_id, position } => PlaybackState::Paused {
                track_id,
                position: self.current_position().unwrap_or(position),
            },
            state => state,
        }
    }

    fn set_on_event(&self, callback: PlaybackEventCallback) {
        self.on_event.replace(Some(Rc::from(callback)));
    }
}

impl GStreamerPlaybackService {
    fn dispatch_sleep_event(&self) {
        if let Some(event) = self.pending_sleep_event.borrow_mut().take()
            && let Some(callback) = self.on_event.borrow().clone()
        {
            // El runtime y el transporte todavía están prestados por resume_after_sleep.
            glib::idle_add_local_once(move || callback(event));
        }
    }

    fn ensure_awake(&self) -> PlaybackResult<()> {
        if self.sleeping.borrow().is_some() {
            Err(PlaybackError::PlaybackFailed)
        } else {
            Ok(())
        }
    }

    fn start_track(&self, source: PlaybackSource, configure_sink: bool) -> PlaybackResult<()> {
        self.ensure_awake()?;
        self.play_after_preroll.set(true);
        let uri = source_uri(&source.location)?;

        self.playbin
            .set_state(gst::State::Null)
            .map_err(|_| PlaybackError::PlaybackFailed)?;
        if configure_sink {
            install_stream_audio_sink(&self.playbin);
        }
        self.playbin.set_property("uri", uri.as_str());
        self.state.replace(PlaybackState::Loading {
            track_id: source.track_id,
        });
        let state_change = self
            .playbin
            .set_state(if self.range.borrow().is_some() {
                gst::State::Paused
            } else {
                gst::State::Playing
            })
            .map_err(|_| PlaybackError::PlaybackFailed)?;
        if !matches!(state_change, gst::StateChangeSuccess::Async) {
            self.state.replace(PlaybackState::Playing {
                track_id: source.track_id,
                position: Duration::ZERO,
            });
        }

        Ok(())
    }

    fn current_position(&self) -> Option<Duration> {
        if self.sleeping.borrow().is_some() {
            return None;
        }
        self.playbin
            .query_position::<gst::ClockTime>()
            .map(duration_from_clock_time)
    }
}

impl Drop for GStreamerPlaybackService {
    fn drop(&mut self) {
        if self.sleeping.get_mut().is_some() {
            return;
        }
        let _ = self.playbin.set_state(gst::State::Null);
    }
}

fn continue_playing(playbin: &gst::Element) {
    let _ = playbin.set_state(gst::State::Playing);
}

fn stop_pipeline_for_sleep(
    element: gst::Element,
    previous: Option<std::sync::mpsc::Receiver<bool>>,
) -> PlaybackResult<std::sync::mpsc::Receiver<bool>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("sustain-sleep-audio".into())
        .spawn(move || {
            if let Some(previous) = previous {
                let _ = previous.recv();
            }
            eprintln!("Sustain300e: suspensión: liberando pipeline y salida de audio");
            let result = element.set_state(gst::State::Null).is_ok();
            eprintln!("Sustain300e: suspensión: pipeline NULL, éxito={result}");
            let _ = tx.send(result);
        })
        .map_err(|_| PlaybackError::BackendUnavailable)?;
    Ok(rx)
}

// Sustain300e: incluso abrir el sink y hacer seek puede esperar a PipeWire.
// Solo el trabajador usa el pipeline hasta que el canal confirma el final.
fn restore_pipeline(
    element: &gst::Element,
    position: Duration,
    stop: Option<Duration>,
    rate: f64,
    playing: bool,
) -> bool {
    #[cfg(not(test))]
    install_stream_audio_sink(element);
    #[cfg(test)]
    {
        // Sustain300e: las pruebas de suspensión jamás abren una salida real.
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build()
            .expect("salida sintética");
        element.set_property("audio-sink", &sink);
    }
    if element.set_state(gst::State::Paused).is_err() {
        return false;
    }
    let (result, current, _) = element.state(gst::ClockTime::from_seconds(3));
    if result.is_err() || current != gst::State::Paused {
        return false;
    }
    if (!position.is_zero() || stop.is_some() || rate != 1.0)
        && element
            .seek(
                rate,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                clock_time_from_duration(position),
                if stop.is_some() {
                    gst::SeekType::Set
                } else {
                    gst::SeekType::None
                },
                stop.map(clock_time_from_duration),
            )
            .is_err()
    {
        return false;
    }
    if playing && element.set_state(gst::State::Playing).is_err() {
        return false;
    }
    let (result, current, _) = element.state(gst::ClockTime::from_seconds(3));
    result.is_ok()
        && current
            == if playing {
                gst::State::Playing
            } else {
                gst::State::Paused
            }
}

fn clock_time_from_duration(duration: Duration) -> gst::ClockTime {
    gst::ClockTime::from_nseconds(duration.as_nanos().min(u128::from(u64::MAX)) as u64)
}

fn duration_from_clock_time(clock_time: gst::ClockTime) -> Duration {
    Duration::from_nanos(clock_time.nseconds())
}

/// The URI `playbin` opens for `location`: a `file://` URI for a library
/// file, a `cdda://` URI naming the drive and the track for a disc track.
fn source_uri(location: &PlaybackLocation) -> PlaybackResult<String> {
    match location {
        PlaybackLocation::File(path) => {
            if path.as_os_str().is_empty() {
                return Err(PlaybackError::MissingSourcePath);
            }
            gst::glib::filename_to_uri(path, None)
                .map(String::from)
                .map_err(|_| PlaybackError::SourceUriFailed)
        }
        PlaybackLocation::AudioCd {
            device,
            track_number,
        } => {
            let device = device.to_str().filter(|device| !device.is_empty());
            let device = device.ok_or(PlaybackError::MissingSourcePath)?;
            let device = gst::glib::uri_escape_string(device, Some("/"), false);
            Ok(format!("cdda://{device}#{track_number}"))
        }
        // Sustain300e: streaming HTTP(S) para YouTube Music (solo audio).
        PlaybackLocation::Url(url) => {
            let trimmed = url.trim();
            if trimmed.is_empty() {
                return Err(PlaybackError::MissingSourcePath);
            }
            if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                Ok(trimmed.to_owned())
            } else {
                Err(PlaybackError::SourceUriFailed)
            }
        }
    }
}

fn message_source_is_playbin(message: &gst::MessageRef, playbin: &gst::Element) -> bool {
    message
        .src()
        .is_some_and(|source| source.as_ptr() == playbin.upcast_ref::<gst::Object>().as_ptr())
}

/// Whether `message` is the sound server asking for a pause. The audio
/// sink relays it as a state request: `pulsesink` turns PulseAudio's (and
/// PipeWire's) cork request into a request for `Paused`.
fn is_pause_request(message: &gst::MessageRef) -> bool {
    matches!(
        message.view(),
        gst::MessageView::RequestState(request) if request.requested_state() == gst::State::Paused
    )
}

fn gst_error_message(error: &gst::message::Error) -> String {
    match error.debug() {
        Some(debug) => format!("{} ({debug})", error.error()),
        None => error.error().to_string(),
    }
}

fn gst_warning_message(warning: &gst::message::Warning) -> String {
    match warning.debug() {
        Some(debug) => format!("{} ({debug})", warning.error()),
        None => warning.error().to_string(),
    }
}

/// Gives the stream `playbin` is about to open an audio sink of its own.
///
/// A `pulsesink` records the device its stream connected to in its own
/// `device` property and keeps it once stopped, so a reused sink opens
/// every later stream pinned to that device: after the user changes the
/// default output while nothing plays, playback would stay on the old
/// device. A fresh sink connects each stream to the default output of
/// the moment, and the sound server moves it along from there.
/// `playbin` must be in `Null`; it carries its volume over to the sink.
fn install_stream_audio_sink(playbin: &gst::Element) {
    if let Some(audio_sink) = pulse_audio_sink() {
        playbin.set_property("audio-sink", &audio_sink);
    }
}

fn pulse_audio_sink() -> Option<gst::Element> {
    let sink = gst::ElementFactory::make(PULSE_SINK_FACTORY).build().ok()?;
    sink.set_property("client-name", APPLICATION_NAME);
    sink.set_property("stream-properties", pulse_stream_properties());
    Some(sink)
}

fn pulse_stream_properties() -> gst::Structure {
    gst::Structure::builder(PULSE_STREAM_PROPERTIES_NAME)
        .field("application.id", APPLICATION_ID)
        .field("application.name", APPLICATION_NAME)
        .field("media.role", "music")
        .build()
}

#[cfg(test)]
mod tests {
    use super::{GStreamerPlaybackService, PlaybackEvent};
    use std::{path::PathBuf, rc::Rc, time::Duration};

    use gst::prelude::*;
    use gstreamer as gst;
    use sustain_domain::{PlayableId, TrackId};

    use super::{
        APPLICATION_ID, APPLICATION_NAME, NullPlaybackService, PULSE_STREAM_PROPERTIES_NAME,
        PlaybackError, PlaybackService, PlaybackState, VolumePercent, is_pause_request,
        pulse_stream_properties,
    };
    use crate::{PlaybackLocation, PlaybackSource, source_uri};

    #[test]
    fn sleep_completion_is_nonblocking_and_handles_worker_failure() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sleep = super::SleepState {
            previous: PlaybackState::Stopped,
            completed: Some(rx),
            result: None,
            restoring: false,
        };
        assert!(!sleep.ready());
        tx.send(true).expect("terminar liberación");
        assert!(sleep.ready());
        assert!(sleep.ready(), "la confirmación no se consume dos veces");
        assert_eq!(sleep.result, Some(true));
        let (tx, rx) = std::sync::mpsc::channel();
        sleep.completed = Some(rx);
        sleep.result = None;
        drop(tx);
        assert!(sleep.ready(), "un trabajador perdido no bloquea el sondeo");
        assert_eq!(sleep.result, Some(false));
    }

    #[test]
    fn null_service_starts_stopped() {
        let playback = NullPlaybackService::new();

        assert_eq!(playback.state(), PlaybackState::Stopped);
    }

    #[test]
    fn null_service_tracks_basic_state_transitions() {
        let playback = NullPlaybackService::new();
        let track_id = positive_track_id();

        assert_eq!(
            playback.play_track(PlaybackSource::file(
                track_id,
                PathBuf::from("/music/track.flac")
            )),
            Ok(())
        );
        assert_eq!(
            playback.state(),
            PlaybackState::Playing {
                track_id,
                position: Duration::ZERO
            }
        );

        assert_eq!(playback.seek(Duration::from_secs(42)), Ok(()));
        assert_eq!(
            playback.state(),
            PlaybackState::Playing {
                track_id,
                position: Duration::from_secs(42)
            }
        );

        assert_eq!(playback.pause(), Ok(()));
        assert_eq!(
            playback.state(),
            PlaybackState::Paused {
                track_id,
                position: Duration::from_secs(42)
            }
        );

        assert_eq!(playback.resume(), Ok(()));
        assert_eq!(
            playback.state(),
            PlaybackState::Playing {
                track_id,
                position: Duration::from_secs(42)
            }
        );

        assert_eq!(playback.stop(), Ok(()));
        assert_eq!(playback.state(), PlaybackState::Stopped);
    }

    #[test]
    fn null_service_rejects_missing_source_path() {
        let playback = NullPlaybackService::new();

        assert_eq!(
            playback.play_track(PlaybackSource::file(positive_track_id(), PathBuf::new())),
            Err(PlaybackError::MissingSourcePath)
        );
    }

    #[test]
    fn null_service_tracks_volume() {
        let playback = NullPlaybackService::new();
        let volume = VolumePercent::new(42).expect("valid test volume");

        assert_eq!(playback.set_volume(volume), Ok(()));

        assert_eq!(playback.volume(), volume);
    }

    #[test]
    fn pulse_stream_properties_identify_sustain_as_music() {
        gst::init().expect("GStreamer init");
        let properties = pulse_stream_properties();

        assert_eq!(properties.name().as_str(), PULSE_STREAM_PROPERTIES_NAME);
        assert_eq!(
            properties
                .get::<String>("application.id")
                .expect("application id property"),
            APPLICATION_ID
        );
        assert_eq!(
            properties
                .get::<String>("application.name")
                .expect("application name property"),
            APPLICATION_NAME
        );
        assert_eq!(
            properties
                .get::<String>("media.role")
                .expect("media role property"),
            "music"
        );
    }

    #[test]
    fn only_a_request_for_paused_is_a_pause_request() {
        gst::init().expect("GStreamer init");
        let request = |state| gst::message::RequestState::builder(state).build();

        assert!(is_pause_request(&request(gst::State::Paused)));
        assert!(!is_pause_request(&request(gst::State::Playing)));
        assert!(!is_pause_request(&gst::message::Eos::new()));
    }

    #[test]
    fn a_disc_track_opens_the_named_track_of_the_named_drive() {
        gst::init().expect("GStreamer init");
        let uri = source_uri(&PlaybackLocation::AudioCd {
            device: PathBuf::from("/dev/sr1"),
            track_number: 4,
        })
        .expect("disc track uri");

        assert_eq!(uri, "cdda:///dev/sr1#4");
        let Ok(source) = gst::ElementFactory::make_with_name("cdparanoiasrc", None) else {
            return;
        };
        source
            .dynamic_cast_ref::<gst::URIHandler>()
            .expect("cdda source handles URIs")
            .set_uri(&uri)
            .expect("cdda source accepts the uri");
        assert_eq!(source.property::<String>("device"), "/dev/sr1");
        assert_eq!(source.property::<u32>("track"), 4);
    }

    #[test]
    fn a_disc_track_without_a_drive_is_refused() {
        assert_eq!(
            source_uri(&PlaybackLocation::AudioCd {
                device: PathBuf::new(),
                track_number: 1,
            }),
            Err(PlaybackError::MissingSourcePath)
        );
    }

    // Sustain300e: datos sintéticos y fakesink; no abre dispositivos de audio.
    #[test]
    fn concurrent_services_construct_all_equalizer_bands() {
        // Sustain300e: cada backend conserva su contexto en el hilo que lo crea.
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    gst::glib::MainContext::new()
                        .with_thread_default(|| {
                            barrier.wait();
                            let service =
                                GStreamerPlaybackService::new().expect("backend paralelo");
                            let proxy = service
                                .equalizer
                                .clone()
                                .dynamic_cast::<gst::ChildProxy>()
                                .expect("bandas");
                            assert_eq!(proxy.children_count(), 10);
                            for (index, frequency) in
                                sustain_domain::equalizer::EQ_FREQUENCIES.iter().enumerate()
                            {
                                assert_eq!(
                                    proxy
                                        .child_by_index(index as u32)
                                        .expect("banda")
                                        .property::<f64>("freq"),
                                    *frequency
                                );
                            }
                        })
                        .expect("contexto propio");
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("construcción concurrente");
        }
    }

    #[test]
    fn equalizer_processes_synthetic_audio_and_changes_gain_without_stopping() {
        gst::glib::MainContext::new()
            .with_thread_default(|| {
                let service =
                    super::GStreamerPlaybackService::new().expect("backend with equalizer plugin");
                let filter = service.playbin.property::<gst::Element>("audio-filter");
                let pipeline = gst::Pipeline::new();
                let source = gst::ElementFactory::make("audiotestsrc")
                    .property("num-buffers", 20i32)
                    .property("volume", 0.01f64)
                    .build()
                    .expect("dato de prueba válido");
                let sink = gst::ElementFactory::make("fakesink")
                    .property("sync", true)
                    .build()
                    .expect("dato de prueba válido");
                pipeline
                    .add_many([&source, &filter, &sink])
                    .expect("dato de prueba válido");
                gst::Element::link_many([&source, &filter, &sink]).expect("dato de prueba válido");
                pipeline
                    .set_state(gst::State::Playing)
                    .expect("dato de prueba válido");
                let (_, before, _) = pipeline.state(gst::ClockTime::from_seconds(2));
                assert_eq!(before, gst::State::Playing);
                let curve = sustain_domain::equalizer::EqualizerCurve {
                    preamp: -60,
                    bands: [0; 10],
                };
                service
                    .set_equalizer(&curve)
                    .expect("dato de prueba válido");
                assert!(
                    (service.preamp.property::<f64>("volume") - 10f64.powf(-0.3)).abs() < 0.000001
                );
                assert_eq!(pipeline.current_state(), gst::State::Playing);
                let message = pipeline
                    .bus()
                    .expect("dato de prueba válido")
                    .timed_pop_filtered(
                        gst::ClockTime::from_seconds(3),
                        &[gst::MessageType::Eos, gst::MessageType::Error],
                    )
                    .expect("audio completes");
                pipeline
                    .set_state(gst::State::Null)
                    .expect("dato de prueba válido");
                assert!(
                    matches!(message.view(), gst::MessageView::Eos(_)),
                    "{message:?}"
                );
                let proxy = service
                    .equalizer
                    .clone()
                    .dynamic_cast::<gst::ChildProxy>()
                    .expect("dato de prueba válido");
                for (index, frequency) in
                    sustain_domain::equalizer::EQ_FREQUENCIES.iter().enumerate()
                {
                    assert_eq!(
                        proxy
                            .child_by_index(index as u32)
                            .expect("dato de prueba válido")
                            .property::<f64>("freq"),
                        *frequency
                    );
                }
            })
            .expect("dato de prueba válido");
    }

    #[test]
    fn song_range_seeks_before_playing_and_ends_at_stop_without_audio_device() {
        gst::init().expect("GStreamer init");
        gst::glib::MainContext::new()
            .with_thread_default(|| {
                let path = std::env::temp_dir().join(format!(
                    "sustain-range-{}-{}.wav",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .expect("hora")
                        .as_nanos()
                ));
                let pipeline = gst::Pipeline::new();
                let source = gst::ElementFactory::make("audiotestsrc")
                    .property("num-buffers", 200i32)
                    .build()
                    .expect("fuente");
                let encoder = gst::ElementFactory::make("wavenc").build().expect("wav");
                let sink = gst::ElementFactory::make("filesink")
                    .property("location", path.to_str().expect("ruta"))
                    .build()
                    .expect("archivo temporal");
                pipeline
                    .add_many([&source, &encoder, &sink])
                    .expect("pipeline");
                gst::Element::link_many([&source, &encoder, &sink]).expect("enlaces");
                pipeline
                    .set_state(gst::State::Playing)
                    .expect("generar wav");
                let message = pipeline
                    .bus()
                    .expect("bus")
                    .timed_pop_filtered(
                        gst::ClockTime::from_seconds(5),
                        &[gst::MessageType::Eos, gst::MessageType::Error],
                    )
                    .expect("fin");
                pipeline.set_state(gst::State::Null).expect("cerrar");
                assert!(
                    matches!(message.view(), gst::MessageView::Eos(_)),
                    "{message:?}"
                );
                let service = GStreamerPlaybackService::new().expect("backend");
                let sink = gst::ElementFactory::make("fakesink")
                    .property("sync", true)
                    .build()
                    .expect("salida simulada");
                service.playbin.set_property("audio-sink", &sink);
                service
                    .set_playback_range(Duration::from_secs(2), Some(Duration::from_millis(2300)))
                    .expect("rango");
                let ended = Rc::new(std::cell::Cell::new(false));
                let done = ended.clone();
                let failure = Rc::new(std::cell::RefCell::new(None));
                let errors = failure.clone();
                service.set_on_event(Box::new(move |event| {
                    if event == PlaybackEvent::TrackEnded {
                        done.set(true);
                    } else if let PlaybackEvent::FatalError(error) = event {
                        errors.replace(Some(error));
                        done.set(true);
                    }
                }));
                service
                    .start_track(PlaybackSource::file(positive_track_id(), &path), false)
                    .expect("reproducir sin dispositivo");
                let deadline = std::time::Instant::now() + Duration::from_secs(4);
                let context = gst::glib::MainContext::ref_thread_default();
                while !ended.get() && std::time::Instant::now() < deadline {
                    context.iteration(false);
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert!(failure.borrow().is_none(), "{:?}", failure.borrow());
                assert!(ended.get(), "el rango debe emitir EOS");
                let position = service.current_position().expect("posición final");
                assert!(
                    position >= Duration::from_millis(2250)
                        && position <= Duration::from_millis(2350),
                    "{position:?}"
                );
                service.stop().expect("parar");
                std::fs::remove_file(path).expect("limpiar wav sintético");
            })
            .expect("contexto");
    }
    #[test]
    fn audiobook_rate_changes_duration_and_preserves_pitch() {
        gst::glib::MainContext::new()
            .with_thread_default(|| {
                let path = std::env::temp_dir()
                    .join(format!("sustain-book-rate-{}.wav", std::process::id()));
                // Sustain300e: tono mono sintético; no se abre ningún dispositivo de audio.
                let sample_rate = 48000u32;
                let data_size = sample_rate * 4 * 2;
                let mut wav = Vec::new();
                wav.extend_from_slice(b"RIFF");
                wav.extend_from_slice(&(36 + data_size).to_le_bytes());
                wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
                wav.extend_from_slice(&sample_rate.to_le_bytes());
                wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
                wav.extend_from_slice(b"\x02\0\x10\0data");
                wav.extend_from_slice(&data_size.to_le_bytes());
                for index in 0..sample_rate * 4 {
                    let phase =
                        f64::from(index) * 440.0 * std::f64::consts::TAU / f64::from(sample_rate);
                    wav.extend_from_slice(&((phase.sin() * 16000.0) as i16).to_le_bytes());
                }
                std::fs::write(&path, wav).expect("tono sintético");
                let service = GStreamerPlaybackService::new().expect("backend");
                let sink = gst::ElementFactory::make("fakesink")
                    .property("sync", true)
                    .property("signal-handoffs", true)
                    .build()
                    .expect("salida simulada");
                let measured = std::sync::Arc::new(std::sync::Mutex::new((0usize, 0usize, 0.0f32)));
                let samples = measured.clone();
                sink.connect("handoff", false, move |values| {
                    let buffer = values[1].get::<gst::Buffer>().expect("buffer");
                    let map = buffer.map_readable().expect("muestras");
                    let mut count = samples.lock().expect("contador");
                    for bytes in map.as_slice().chunks_exact(4) {
                        let sample = f32::from_le_bytes(bytes.try_into().expect("float"));
                        count.0 += 1;
                        if sample >= 0.0 && count.2 < 0.0 {
                            count.1 += 1;
                        }
                        count.2 = sample;
                    }
                    None
                });
                service.playbin.set_property("audio-sink", &sink);
                assert!(service.set_rate(f64::NAN).is_err());
                service.set_rate(2.0).expect("doble velocidad");
                service
                    .set_playback_range(Duration::from_secs(1), Some(Duration::from_secs(3)))
                    .expect("rango");
                let ended = Rc::new(std::cell::Cell::new(false));
                let done = ended.clone();
                let failure = Rc::new(std::cell::RefCell::new(None));
                let errors = failure.clone();
                service.set_on_event(Box::new(move |event| match event {
                    PlaybackEvent::TrackEnded => done.set(true),
                    PlaybackEvent::FatalError(error) => {
                        errors.replace(Some(error));
                        done.set(true);
                    }
                    _ => {}
                }));
                let started = std::time::Instant::now();
                service
                    .start_track(PlaybackSource::file(positive_track_id(), &path), false)
                    .expect("reproducir");
                let context = gst::glib::MainContext::ref_thread_default();
                while !ended.get() && started.elapsed() < Duration::from_secs(4) {
                    context.iteration(false);
                    std::thread::sleep(Duration::from_millis(2));
                }
                assert!(failure.borrow().is_none(), "{:?}", failure.borrow());
                assert!(ended.get(), "el recorte debe terminar");
                assert!(
                    started.elapsed() < Duration::from_millis(1800),
                    "debe durar cerca de un segundo"
                );
                let (frames, crossings, _) = *measured.lock().expect("medición");
                let seconds = frames as f64 / f64::from(sample_rate);
                let frequency = crossings as f64 / seconds;
                assert!(
                    (0.8..1.2).contains(&seconds),
                    "duración de muestras: {seconds}"
                );
                assert!((420.0..460.0).contains(&frequency), "tono: {frequency}");
                service.stop().expect("parar");
                std::fs::remove_file(path).expect("limpiar tono");
            })
            .expect("contexto");
    }

    #[test]
    fn sound_check_gain_limits_float_peaks() {
        gst::glib::MainContext::new()
            .with_thread_default(|| {
                let service = GStreamerPlaybackService::new().expect("backend");
                service.set_track_gain(10.0).expect("ganancia");
                let filter = service.playbin.property::<gst::Element>("audio-filter");
                let source = gst::ElementFactory::make("audiotestsrc")
                    .property("num-buffers", 5i32)
                    .property("volume", 1.0f64)
                    .build()
                    .expect("fuente");
                let sink = gst::ElementFactory::make("fakesink")
                    .property("signal-handoffs", true)
                    .build()
                    .expect("salida");
                let peak = std::sync::Arc::new(std::sync::Mutex::new(0.0f32));
                let measured = peak.clone();
                sink.connect("handoff", false, move |values| {
                    let buffer = values[1].get::<gst::Buffer>().expect("buffer");
                    let map = buffer.map_readable().expect("muestras");
                    let max = map
                        .as_slice()
                        .chunks_exact(4)
                        .map(|v| f32::from_le_bytes(v.try_into().expect("float")).abs())
                        .fold(0.0f32, f32::max);
                    let mut peak = measured.lock().expect("pico");
                    *peak = peak.max(max);
                    None
                });
                let pipeline = gst::Pipeline::new();
                pipeline
                    .add_many([&source, &filter, &sink])
                    .expect("pipeline");
                gst::Element::link_many([&source, &filter, &sink]).expect("enlaces");
                pipeline.set_state(gst::State::Playing).expect("reproducir");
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
                let peak = *peak.lock().expect("pico");
                assert!((0.99..=1.000001).contains(&peak), "{peak}");
            })
            .expect("contexto");
    }

    fn positive_track_id() -> PlayableId {
        match TrackId::new(1) {
            Some(track_id) => PlayableId::Library(track_id),
            None => unreachable!("hard-coded positive track id should be valid"),
        }
    }
}
