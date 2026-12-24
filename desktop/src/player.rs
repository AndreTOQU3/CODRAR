//! Reprodução do som aberto na prévia.
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player as Voice, buffer::SamplesBuffer};
use rustyrar_core::cod::audio::Pcm;
use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

#[derive(Default)]
pub struct Player {
    // O dispositivo só é aberto na primeira reprodução.
    device: Option<MixerDeviceSink>,
    voice: Option<Voice>,
    pub error: Option<String>,
}

impl Player {
    pub fn play(&mut self, pcm: &Arc<Pcm>, from: Duration, volume: f32, gain: f32) {
        self.stop();
        self.error = None;
        if self.device.is_none() {
            match DeviceSinkBuilder::open_default_sink() {
                Ok(mut d) => {
                    d.log_on_drop(false);
                    self.device = Some(d);
                }
                Err(e) => {
                    self.error = Some(format!("Nenhuma saída de áudio disponível: {e}"));
                    return;
                }
            }
        }
        let (Some(device), Some(ch), Some(rate)) = (&self.device, NonZero::new(pcm.channels), NonZero::new(pcm.rate)) else { return };
        // Começar já no ponto pedido evita depender de busca na fila.
        let start = (from.as_secs_f64() * f64::from(pcm.rate)) as usize * usize::from(pcm.channels);
        // O volume que o som terá no jogo, do mesmo jeito que ele seria gravado.
        let made = (gain != 1.0).then(|| pcm.louder(gain));
        let samples = made.as_ref().map_or(&pcm.samples, |p| &p.samples);
        let data: Vec<f32> = samples[start.min(samples.len())..].iter().map(|&s| f32::from(s) / 32768.0).collect();
        let voice = Voice::connect_new(device.mixer());
        voice.set_volume(volume);
        voice.append(SamplesBuffer::new(ch, rate, data));
        self.voice = Some(voice);
    }

    pub fn stop(&mut self) {
        if let Some(v) = self.voice.take() {
            v.stop();
        }
    }
    pub fn toggle(&self) {
        if let Some(v) = &self.voice {
            if v.is_paused() { v.play() } else { v.pause() }
        }
    }
    pub fn set_volume(&self, volume: f32) {
        if let Some(v) = &self.voice {
            v.set_volume(volume);
        }
    }
    pub fn active(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| !v.empty())
    }
    pub fn playing(&self) -> bool {
        self.voice.as_ref().is_some_and(|v| !v.empty() && !v.is_paused())
    }
    pub fn finished(&self) -> bool {
        self.voice.as_ref().is_some_and(Voice::empty)
    }
    /// Tempo tocado desde o último `play`.
    pub fn elapsed(&self) -> Duration {
        self.voice.as_ref().map(Voice::get_pos).unwrap_or_default()
    }
}
