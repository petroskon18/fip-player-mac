//! Live stream playback: HTTP -> symphonia decoder -> rodio.

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::buffer::SamplesBuffer;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Stopped,
    Connecting,
    Playing,
    Error(String),
}

pub struct Audio {
    sink: rodio::MixerDeviceSink,
    current: Option<(Arc<rodio::Player>, Arc<AtomicBool>)>,
    pub status: Arc<Mutex<Status>>,
    volume: f32,
}

impl Audio {
    pub fn new() -> Result<Self, String> {
        let mut sink = open_output()?;
        sink.log_on_drop(false);
        Ok(Self { sink, current: None, status: Arc::new(Mutex::new(Status::Stopped)), volume: 0.8 })
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Some((p, _)) = &self.current {
            p.set_volume(v);
        }
    }

    pub fn stop(&mut self) {
        if let Some((player, stop)) = self.current.take() {
            stop.store(true, Ordering::SeqCst);
            player.stop();
        }
        *self.status.lock().unwrap() = Status::Stopped;
    }

    /// Start a live stream. `fallback` is tried if `url` fails before producing audio.
    pub fn play(&mut self, url: String, fallback: Option<String>, ctx: eframe::egui::Context) {
        self.stop();
        let player = Arc::new(rodio::Player::connect_new(self.sink.mixer()));
        player.set_volume(self.volume);
        let stop = Arc::new(AtomicBool::new(false));
        self.current = Some((player.clone(), stop.clone()));
        let status = self.status.clone();
        *status.lock().unwrap() = Status::Connecting;

        std::thread::spawn(move || {
            let mut urls = vec![url];
            urls.extend(fallback);
            let mut last_err = String::new();
            for u in urls {
                match stream(&u, &player, &stop, &status, &ctx) {
                    Ok(()) => return,
                    Err((started, e)) => {
                        last_err = e;
                        if started || stop.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                }
            }
            if !stop.load(Ordering::SeqCst) {
                *status.lock().unwrap() = Status::Error(last_err);
                ctx.request_repaint();
            }
        });
    }
}

/// Open the default output device. rodio asks for a fixed ~50 ms buffer, which
/// some devices (e.g. Bluetooth headsets capped at 1024 frames) reject, so clamp
/// it to the device's supported range, then fall back to the OS default buffer,
/// then to any other output device.
fn open_output() -> Result<rodio::MixerDeviceSink, String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    use rodio::cpal::{BufferSize, SupportedBufferSize};
    use rodio::DeviceSinkBuilder;

    let try_device = |d: rodio::cpal::Device| -> Result<rodio::MixerDeviceSink, String> {
        let cfg = d.default_output_config().map_err(|e| e.to_string())?;
        // ~50 ms of audio, kept inside what the device supports
        let wanted = (cfg.sample_rate() / 20).next_power_of_two();
        let buffer = match cfg.buffer_size() {
            SupportedBufferSize::Range { min, max } => BufferSize::Fixed(wanted.clamp(*min, *max)),
            SupportedBufferSize::Unknown => BufferSize::Default,
        };
        DeviceSinkBuilder::from_device(d.clone())
            .and_then(|b| b.with_buffer_size(buffer).open_stream())
            .or_else(|_| DeviceSinkBuilder::from_device(d).and_then(|b| b.with_buffer_size(BufferSize::Default).open_stream()))
            .map_err(|e| e.to_string())
    };

    let host = rodio::cpal::default_host();
    let default = host.default_output_device().ok_or("No output device")?;
    let first_err = match try_device(default) {
        Ok(s) => return Ok(s),
        Err(e) => e,
    };
    if let Ok(devices) = host.output_devices() {
        for d in devices {
            if let Ok(s) = try_device(d) {
                return Ok(s);
            }
        }
    }
    Err(first_err)
}

/// Returns Err((had_started_playing, message)) on failure.
fn stream(
    url: &str,
    player: &rodio::Player,
    stop: &AtomicBool,
    status: &Mutex<Status>,
    ctx: &eframe::egui::Context,
) -> Result<(), (bool, String)> {
    let resp = ureq::get(url).call().map_err(|e| (false, format!("Connection failed: {e}")))?;
    let reader = resp.into_body().into_reader();
    let mss = MediaSourceStream::new(Box::new(ReadOnlySource::new(reader)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(if url.ends_with(".mp3") { "mp3" } else { "aac" });

    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| (false, format!("Unsupported stream: {e}")))?;
    let track = format.default_track(TrackType::Audio).ok_or((false, "No audio track".to_string()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or((false, "No audio params".to_string()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| (false, format!("Decoder error: {e}")))?;

    let mut started = false;
    let mut buf: Vec<f32> = Vec::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => return Err((started, "Stream ended".into())),
            Err(SymError::ResetRequired) => continue,
            Err(e) => return Err((started, format!("Stream error: {e}"))),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err((started, format!("Decode error: {e}"))),
        };
        let spec = decoded.spec();
        let (Some(ch), Some(rate)) =
            (NonZero::new(spec.channels().count() as u16), NonZero::new(spec.rate()))
        else {
            continue;
        };
        buf.resize(decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved(&mut buf);
        player.append(SamplesBuffer::new(ch, rate, buf.clone()));

        if !started {
            started = true;
            *status.lock().unwrap() = Status::Playing;
            ctx.request_repaint();
        }
        // Don't let the queue grow unbounded if the server bursts data.
        while player.len() > 400 && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
