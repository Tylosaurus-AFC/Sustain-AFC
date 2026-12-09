// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 AnnoyingTechnology

// Sustain300e: rama desmontable; al cerrar no quedan FFT, cola ni temporizador.
use super::*;
use std::time::Instant;

// Sustain300e: 32 bandas a 25 Hz (40 ms) bastan para el visualizador y recortan
// a la mitad el tamaño de la FFT y el tráfico de mensajes en el bus de GStreamer.
pub const SPECTRUM_BANDS: usize = 32;

#[derive(Clone, Debug)]
pub struct SpectrumFrame {
    pub bands: [f32; SPECTRUM_BANDS],
    pub captured: Instant,
}

pub(super) struct Analyzer {
    pub enabled: Rc<std::cell::Cell<bool>>,
    pub tee: gst::Element,
    pub output: gst::Element,
    parent: gst::Bin,
    branch: RefCell<Option<(gst::Bin, gst::Pad)>>,
    pub frame: Rc<RefCell<Option<SpectrumFrame>>>,
}

impl Analyzer {
    pub fn new(parent: &gst::Bin) -> PlaybackResult<Self> {
        let tee = gst::ElementFactory::make("tee")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        let output = gst::ElementFactory::make("identity")
            .build()
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        parent
            .add_many([&tee, &output])
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        tee.link(&output)
            .map_err(|_| PlaybackError::BackendUnavailable)?;
        Ok(Self {
            enabled: Rc::default(),
            tee,
            output,
            parent: parent.clone(),
            branch: RefCell::new(None),
            frame: Rc::default(),
        })
    }

    pub fn set_enabled(&self, enabled: bool) -> PlaybackResult<()> {
        if enabled == self.branch.borrow().is_some() {
            return Ok(());
        }
        if enabled {
            // El sink sigue el reloj: playbin también lo consulta para la posición;
            // sin sync anunciaría audio decodificado por adelantado y rompería el fundido.
            let bin = gst::parse::bin_from_description(
                "queue leaky=downstream max-size-buffers=2 max-size-bytes=0 max-size-time=0 ! spectrum bands=32 interval=40000000 threshold=-80 post-messages=true message-phase=false ! fakesink sync=true async=false", true
            ).map_err(|_| PlaybackError::BackendUnavailable)?;
            self.parent
                .add(&bin)
                .map_err(|_| PlaybackError::BackendUnavailable)?;
            let pad = self
                .tee
                .request_pad_simple("src_%u")
                .ok_or(PlaybackError::BackendUnavailable)?;
            let sink = bin
                .static_pad("sink")
                .ok_or(PlaybackError::BackendUnavailable)?;
            if pad.link(&sink).is_err() || bin.sync_state_with_parent().is_err() {
                let _ = pad.unlink(&sink);
                self.tee.release_request_pad(&pad);
                let _ = bin.set_state(gst::State::Null);
                let _ = self.parent.remove(&bin);
                return Err(PlaybackError::BackendUnavailable);
            }
            self.branch.replace(Some((bin, pad)));
            self.enabled.set(true);
        } else if let Some((bin, pad)) = self.branch.borrow_mut().take() {
            self.enabled.set(false);
            // Unlink es seguro mientras tee empuja: su salida principal permanece enlazada.
            if let Some(sink) = bin.static_pad("sink") {
                let _ = pad.unlink(&sink);
            }
            self.tee.release_request_pad(&pad);
            let _ = bin.set_state(gst::State::Null);
            let _ = self.parent.remove(&bin);
            self.frame.replace(None);
        }
        Ok(())
    }
}

pub(super) fn read_message(
    message: &gst::message::Element,
    frame: &RefCell<Option<SpectrumFrame>>,
) {
    let Some(s) = message.structure().filter(|s| s.name() == "spectrum") else {
        return;
    };
    let Ok(values) = s.get::<gst::List>("magnitude") else {
        return;
    };
    let mut bands = [0.0; SPECTRUM_BANDS];
    for (band, value) in bands.iter_mut().zip(values.iter()) {
        *band = value.get::<f32>().map_or(0.0, normalize);
    }
    frame.replace(Some(SpectrumFrame {
        bands,
        captured: Instant::now(),
    }));
}

fn normalize(db: f32) -> f32 {
    if db.is_finite() {
        ((db + 80.0) / 80.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normaliza_silencio_picos_y_valores_invalidos() {
        assert_eq!(normalize(-80.0), 0.0);
        assert_eq!(normalize(-40.0), 0.5);
        assert_eq!(normalize(20.0), 1.0);
        assert_eq!(normalize(f32::NAN), 0.0);
    }

    #[test]
    fn visualizador_sintetico_monta_recibe_y_desmonta_sin_parar_audio() {
        gst::init().expect("GStreamer");
        let pipeline = gst::Pipeline::new();
        let source = gst::ElementFactory::make("audiotestsrc")
            .property("is-live", true)
            .build()
            .expect("fuente");
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", true)
            .build()
            .expect("salida");
        let filter = gst::Bin::new();
        let analyzer = Analyzer::new(&filter).expect("analizador");
        pipeline
            .add_many([&source, filter.upcast_ref(), &sink])
            .expect("pipeline");
        // La prueba conecta los elementos directamente dentro de un mismo pipeline.
        let input = gst::GhostPad::with_target(&analyzer.tee.static_pad("sink").expect("entrada"))
            .expect("ghost");
        let output =
            gst::GhostPad::with_target(&analyzer.output.static_pad("src").expect("salida"))
                .expect("ghost");
        filter.add_pad(&input).expect("entrada");
        filter.add_pad(&output).expect("salida");
        gst::Element::link_many([&source, filter.upcast_ref(), &sink]).expect("enlazar");
        pipeline.set_state(gst::State::Playing).expect("reproducir");
        let bus = pipeline.bus().expect("bus");
        for _ in 0..3 {
            analyzer.set_enabled(true).expect("abrir");
            let deadline = Instant::now() + Duration::from_secs(2);
            while analyzer.frame.borrow().is_none() && Instant::now() < deadline {
                if let Some(message) = bus.timed_pop(gst::ClockTime::from_mseconds(50)) {
                    assert!(
                        !matches!(message.view(), gst::MessageView::Error(_)),
                        "{message:?}"
                    );
                    if let gst::MessageView::Element(e) = message.view() {
                        read_message(e, &analyzer.frame);
                    }
                }
            }
            assert!(
                analyzer
                    .frame
                    .borrow()
                    .as_ref()
                    .expect("cuadro")
                    .bands
                    .iter()
                    .any(|v| *v > 0.1)
            );
            analyzer.set_enabled(false).expect("cerrar");
            assert_eq!(analyzer.tee.num_src_pads(), 1);
            assert!(analyzer.frame.borrow().is_none());
        }
        assert_eq!(pipeline.current_state(), gst::State::Playing);
        pipeline.set_state(gst::State::Null).expect("parar");
    }
}
