// Audio engine: symphonia decode thread -> lock-free sample queue -> output callback
// (resample -> 10-band biquad EQ + preamp + volume -> analyser tap -> device).
// Mirrors the Web Audio graph of the original app: media -> EQ chain -> analyser -> out.
// On non-Windows builds a silent pacing backend keeps the whole app buildable/testable.

use std::collections::VecDeque;
#[cfg(windows)]
use biquad::Biquad;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;
use crossbeam_queue::ArrayQueue;

use crate::models::Track;
#[cfg(windows)]
use crate::models::EQ_FREQS;

pub const FFT_SIZE: usize = 2048;
const QUEUE_CAP: usize = 1 << 19; // ~5.5 s of stereo f32 @ 48 kHz
const MAX_PACKET_FRAMES: u64 = 16384;

pub enum Event {
    Ended,
    Error(String),
}

#[derive(Clone)]
struct EqState {
    ver: u64,
    gains: [f32; 10],
    preamp: f32,
}

pub struct Shared {
    pub queue: ArrayQueue<f32>, // interleaved samples at FILE rate
    pub paused: AtomicBool,
    pub eof: AtomicBool,
    pub closed: AtomicBool, // true when no track is loaded
    pub seek: Mutex<Option<f64>>,
    pub gen: AtomicU32,      // bumped on every new track / seek
    pub base_ms: AtomicU64,  // position (ms) at the moment gen changed
    pub consumed: AtomicU64, // output frames consumed since gen changed
    pub dev_rate: AtomicU32,
    pub file_rate: AtomicU32,
    pub file_channels: AtomicU32,
    pub duration_ms: AtomicU64,
    vol_bits: AtomicU32,
    eq: Mutex<EqState>,
    analyse: AtomicBool,
    pub analyser: Mutex<VecDeque<f32>>, // latest FFT_SIZE mono samples, post-EQ
}

impl Shared {
    fn eq_snapshot(&self) -> EqState {
        self.eq.lock().unwrap().clone()
    }

    fn push_analyser(&self, mono: f32) {
        if !self.analyse.load(Ordering::Relaxed) {
            return;
        }
        let mut ring = self.analyser.lock().unwrap();
        if ring.len() >= FFT_SIZE {
            ring.pop_front();
        }
        ring.push_back(mono);
    }

    pub fn drain_queue(&self) {
        while self.queue.pop().is_some() {}
    }

    fn vol(&self) -> f32 {
        f32::from_bits(self.vol_bits.load(Ordering::Relaxed))
    }

    fn preamp_gain(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }
}

pub struct Player {
    shared: Arc<Shared>,
    events_tx: Sender<Event>,
    decode: Mutex<Option<std::thread::JoinHandle<()>>>,
    backend: Mutex<Option<Backend>>,
    out_failed: AtomicBool,
}

enum Backend {
    #[cfg(windows)]
    Cpal(cpal::Stream),
    #[cfg(not(windows))]
    Stub(std::thread::JoinHandle<()>),
    None,
}

impl Player {
    pub fn new() -> (Player, Receiver<Event>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared {
            queue: ArrayQueue::new(QUEUE_CAP),
            paused: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            closed: AtomicBool::new(true),
            seek: Mutex::new(None),
            gen: AtomicU32::new(0),
            base_ms: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
            dev_rate: AtomicU32::new(48000),
            file_rate: AtomicU32::new(48000),
            file_channels: AtomicU32::new(2),
            duration_ms: AtomicU64::new(0),
            vol_bits: AtomicU32::new((0.8f32).to_bits()),
            eq: Mutex::new(EqState { ver: 0, gains: [0.0; 10], preamp: 0.0 }),
            analyse: AtomicBool::new(false),
            analyser: Mutex::new(VecDeque::with_capacity(FFT_SIZE)),
        });
        (
            Player {
                shared,
                events_tx: tx,
                decode: Mutex::new(None),
                backend: Mutex::new(None),
                out_failed: AtomicBool::new(false),
            },
            rx,
        )
    }

    pub fn set_volume(&self, v: f32) {
        self.shared.vol_bits.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_eq(&self, gains: [f32; 10], preamp: f32) {
        let mut eq = self.shared.eq.lock().unwrap();
        let ver = eq.ver.wrapping_add(1);
        *eq = EqState { ver, gains, preamp };
    }

    pub fn pause(&self, p: bool) {
        self.shared.paused.store(p, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    pub fn has_track(&self) -> bool {
        !self.shared.closed.load(Ordering::Relaxed)
    }

    pub fn position(&self) -> f64 {
        let dev = self.shared.dev_rate.load(Ordering::Relaxed).max(1) as f64;
        self.shared.base_ms.load(Ordering::Relaxed) as f64 / 1000.0
            + self.shared.consumed.load(Ordering::Relaxed) as f64 / dev
    }

    pub fn duration(&self) -> f64 {
        self.shared.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }

    pub fn seek(&self, t: f64) {
        let t = t.max(0.0);
        *self.shared.seek.lock().unwrap() = Some(t);
        self.shared.gen.fetch_add(1, Ordering::Relaxed);
        self.shared.base_ms.store((t * 1000.0) as u64, Ordering::Relaxed);
        self.shared.consumed.store(0, Ordering::Relaxed);
    }

    /// Stop the current track (leaves the player idle).
    pub fn stop(&self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.shared.paused.store(false, Ordering::Relaxed);
        self.shared.eof.store(false, Ordering::Relaxed);
        if let Some(h) = self.decode.lock().unwrap().take() {
            let _ = h.join();
        }
        self.shared.drain_queue();
        self.shared.analyser.lock().unwrap().clear();
        self.shared.consumed.store(0, Ordering::Relaxed);
    }

    /// Start playing `track` from `start` seconds (replaces whatever is playing).
    pub fn play(&mut self, track: &Track, start: f64) {
        self.stop();
        self.out_failed.store(false, Ordering::Relaxed);
        self.shared.duration_ms.store((track.duration.max(0.0) * 1000.0) as u64, Ordering::Relaxed);
        self.shared.base_ms.store((start.max(0.0) * 1000.0) as u64, Ordering::Relaxed);
        self.shared.consumed.store(0, Ordering::Relaxed);
        self.shared.gen.fetch_add(1, Ordering::Relaxed);
        self.shared.paused.store(false, Ordering::Relaxed);
        let shared = Arc::clone(&self.shared);
        let path = track.path.clone();
        let events = self.events_tx.clone();
        let handle = std::thread::Builder::new()
            .name("ronova-decode".into())
            .spawn(move || decode_loop(shared, path, start, events))
            .ok();
        *self.decode.lock().unwrap() = handle;
        self.ensure_backend();
    }

    fn ensure_backend(&mut self) {
        #[cfg(windows)]
        {
            let mut slot = self.backend.lock().unwrap();
            if matches!(*slot, Some(Backend::Cpal(_))) || self.out_failed.load(Ordering::Relaxed) {
                return;
            }
            match build_cpal(Arc::clone(&self.shared)) {
                Ok(stream) => *slot = Some(Backend::Cpal(stream)),
                Err(e) => {
                    self.out_failed.store(true, Ordering::Relaxed);
                    let _ = self.events_tx.send(Event::Error(format!("Audio output failed: {e}")));
                }
            }
        }
        #[cfg(not(windows))]
        {
            let mut slot = self.backend.lock().unwrap();
            if matches!(*slot, Some(Backend::Stub(_))) {
                return;
            }
            let shared = Arc::clone(&self.shared);
            if let Ok(h) = std::thread::Builder::new().name("ronova-output".into()).spawn(move || stub_loop(shared)) {
                *slot = Some(Backend::Stub(h));
            }
        }
    }

    pub fn set_analyser(&self, enabled: bool) {
        if self.shared.analyse.swap(enabled, Ordering::Relaxed) && !enabled {
            self.shared.analyser.lock().unwrap().clear();
        }
    }

    /// FFT snapshot for the visualizer: (64 log-spaced magnitude bins 0..1, waveform points -1..1).
    pub fn spectrum(&self) -> (Vec<f32>, Vec<f32>) {
        use rustfft::num_complex::Complex;
        use rustfft::FftPlanner;
        let ring = self.shared.analyser.lock().unwrap();
        let mut buf: Vec<rustfft::num_complex::Complex<f32>> =
            ring.iter().copied().map(|s| Complex::new(s, 0.0)).collect();
        let wave: Vec<f32> = ring.iter().step_by((ring.len() / 64).max(1)).take(64).copied().collect();
        drop(ring);
        buf.resize(FFT_SIZE, Complex::new(0.0, 0.0));
        // Blackman window, like the Web Audio AnalyserNode.
        let n = FFT_SIZE as f32;
        for (i, s) in buf.iter_mut().enumerate() {
            let x = i as f32 / n;
            let w =
                0.42 - 0.5 * (2.0 * std::f32::consts::PI * x).cos() + 0.08 * (4.0 * std::f32::consts::PI * x).cos();
            *s = Complex::new(s.re * w, s.im * w);
        }
        static FFT: std::sync::OnceLock<Arc<dyn rustfft::Fft<f32>>> = std::sync::OnceLock::new();
        let fft = FFT.get_or_init(|| FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE));
        fft.process(&mut buf);
        let bins = FFT_SIZE / 2;
        let scale = FFT_SIZE as f32 / 4.0;
        let mags: Vec<f32> = buf[..bins]
            .iter()
            .map(|c| (c.norm_sqr().sqrt() / scale).min(1.0))
            .collect();
        // 64 log-spaced bins from ~40 Hz to ~16 kHz
        let mut freq = Vec::with_capacity(64);
        for i in 0..64 {
            let lo = 40.0f32 * (16000.0f32 / 40.0).powf(i as f32 / 64.0);
            let hi = 40.0f32 * (16000.0f32 / 40.0).powf((i + 1) as f32 / 64.0);
            let a = bin_of(lo, bins);
            let b = (bin_of(hi, bins) + 1).clamp(a + 1, bins);
            let v = mags[a..b].iter().fold(0.0f32, |m, v| m.max(*v));
            freq.push(v);
        }
        (freq, wave)
    }
}

fn bin_of(hz: f32, bins: usize) -> usize {
    // FFT bin width = sample_rate / FFT_SIZE; approximate with 48 kHz reference.
    let bin_hz = 48000.0 / FFT_SIZE as f32;
    ((hz / bin_hz) as usize).min(bins - 1)
}

// ---------------------------------------------------------- decode thread ---

fn decode_loop(shared: Arc<Shared>, path: String, start: f64, events: Sender<Event>) {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::formats::SeekMode;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            let _ = events.send(Event::Error(format!("Could not open file: {e}")));
            return;
        }
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(&path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = match symphonia::default::get_probe().format(
        &hint,
        mss,
        &symphonia::core::formats::FormatOptions::default(),
        &MetadataOptions::default(),
    ) {
            Ok(p) => p,
            Err(e) => {
                let _ = events.send(Event::Error(format!("Could not decode this file: {e}")));
                return;
            }
        };
    let mut reader = probed.format;
    let track = match reader.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL) {
        Some(t) => t.clone(),
        None => {
            let _ = events.send(Event::Error("No audio track in this file.".into()));
            return;
        }
    };
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(48000);
    let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2);
    shared.file_rate.store(sample_rate, Ordering::Relaxed);
    shared.file_channels.store(channels as u32, Ordering::Relaxed);

    let mut decoder =
        match symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()) {
            Ok(d) => d,
            Err(e) => {
                let _ = events.send(Event::Error(format!("Codec error: {e}")));
                return;
            }
        };

    if start > 0.5 {
        let _ = reader.seek(
            SeekMode::Accurate,
            symphonia::core::formats::SeekTo::Time {
                time: symphonia::core::units::Time::new(start as u64, start.fract()),
                track_id: Some(track_id),
            },
        );
        let _ = decoder.reset();
    }

    shared.closed.store(false, Ordering::Relaxed);
    let mut sbuf: Option<SampleBuffer<f32>> = None;

    loop {
        if shared.closed.load(Ordering::Relaxed) {
            return;
        }
        // Seek requests picked up between packets.
        if let Some(t) = shared.seek.lock().unwrap().take() {
            shared.drain_queue();
            let _ = reader.seek(
                SeekMode::Accurate,
                symphonia::core::formats::SeekTo::Time {
                    time: symphonia::core::units::Time::new(t as u64, t.fract()),
                    track_id: Some(track_id),
                },
            );
            let _ = decoder.reset();
            continue;
        }

        let packet = match reader.next_packet() {
            Ok(p) => p,
            Err(e) => match e {
                symphonia::core::errors::Error::IoError(err)
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    break; // end of file
                }
                symphonia::core::errors::Error::ResetRequired => {
                    let _ = decoder.reset();
                    continue;
                }
                _ => {
                    let _ = events.send(Event::Error(format!("Decode error: {e}")));
                    return;
                }
            },
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = decoded.spec().clone();
                let sbuf = sbuf.get_or_insert_with(|| SampleBuffer::<f32>::new(MAX_PACKET_FRAMES, spec));
                sbuf.copy_interleaved_ref(decoded);
                let samples = sbuf.samples();
                let mut i = 0;
                while i < samples.len() {
                    if shared.closed.load(Ordering::Relaxed) {
                        return;
                    }
                    match shared.queue.push(samples[i]) {
                        Ok(()) => i += 1,
                        Err(_) => std::thread::sleep(Duration::from_millis(4)),
                    }
                }
            }
            Err(e) => {
                let _ = events.send(Event::Error(format!("Decode error: {e}")));
                return;
            }
        }
    }

    // End of stream: wait for the output to drain what is left, then report.
    shared.eof.store(true, Ordering::Relaxed);
    for _ in 0..2000 {
        if shared.closed.load(Ordering::Relaxed) {
            return;
        }
        if shared.queue.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = events.send(Event::Ended);
}

// -------------------------------------------------------- windows output ---

#[cfg(windows)]
struct CallbackState {
    last_gen: u32,
    last_eq_ver: u64,
    bands: Vec<(biquad::DirectForm1<f32>, biquad::DirectForm1<f32>)>,
    // linear resampler (file rate -> device rate)
    prev_l: f32,
    prev_r: f32,
    cur_l: f32,
    cur_r: f32,
    phase: f64,
    primed: bool,
}

#[cfg(windows)]
fn build_cpal(shared: Arc<Shared>) -> Result<cpal::Stream, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "no audio output device".to_string())?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = supported.sample_rate().0;
    let channels = supported.channels().max(1);
    shared.dev_rate.store(rate, Ordering::Relaxed);
    let config = cpal::StreamConfig {
        channels,
        sample_rate: supported.sample_rate(),
        buffer_size: cpal::BufferSize::Default,
    };
    let mut state = CallbackState {
        last_gen: u32::MAX,
        last_eq_ver: 0,
        bands: Vec::new(),
        prev_l: 0.0,
        prev_r: 0.0,
        cur_l: 0.0,
        cur_r: 0.0,
        phase: 0.0,
        primed: false,
    };
    let err_fn = move |e| eprintln!("ronova audio: {e}");
    let stream = device
        .build_output_stream(
            &config,
            move |out: &mut [f32], _| callback(&shared, &mut state, out),
            err_fn,
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

#[cfg(windows)]
fn rebuild_bands(state: &mut CallbackState, gains: [f32; 10], rate: u32) {
    use biquad::{Coefficients, ToHertz};
    let fs = rate as f32;
    state.bands.clear();
    for (i, f) in EQ_FREQS.iter().enumerate() {
        let f0 = f.min(fs * 0.45).max(10.0);
        let ty = match i {
            0 => biquad::Type::LowShelf(gains[i]),
            9 => biquad::Type::HighShelf(gains[i]),
            _ => biquad::Type::PeakingEQ(gains[i]),
        };
        if let Ok(c) = Coefficients::<f32>::from_params(ty, fs.hz(), f0.hz(), 1.1) {
            state.bands.push((biquad::DirectForm1::<f32>::new(c), biquad::DirectForm1::<f32>::new(c)));
        }
    }
}

#[cfg(windows)]
fn pop_frame(shared: &Shared, file_ch: usize) -> Option<(f32, f32)> {
    // Pulls one interleaved frame from the queue and collapses it to stereo.
    if file_ch == 1 {
        let s = shared.queue.pop()?;
        return Some((s, s));
    }
    let l = shared.queue.pop()?;
    let r = shared.queue.pop().unwrap_or(l);
    if file_ch > 2 {
        for _ in 2..file_ch {
            let _ = shared.queue.pop();
        }
        return Some((l * 0.5, r * 0.5));
    }
    Some((l, r))
}

#[cfg(windows)]
fn callback(shared: &Arc<Shared>, state: &mut CallbackState, out: &mut [f32]) {
    let dev_rate = shared.dev_rate.load(Ordering::Relaxed).max(1);
    let file_rate = shared.file_rate.load(Ordering::Relaxed).max(1);
    let file_ch = shared.file_channels.load(Ordering::Relaxed).max(1) as usize;
    let dev_ch = if out.is_empty() { 2 } else { (out.len() / (out.len() / 2).max(1)).min(8) };
    let frames = out.len() / dev_ch.max(1);

    // generation / EQ bookkeeping
    let gen = shared.gen.load(Ordering::Relaxed);
    if state.last_gen != gen {
        state.last_gen = gen;
        state.primed = false;
        state.phase = 0.0;
        shared.consumed.store(0, Ordering::Relaxed);
    }
    let eq = shared.eq_snapshot();
    if eq.ver != state.last_eq_ver || state.bands.is_empty() {
        state.last_eq_ver = eq.ver;
        rebuild_bands(state, eq.gains, dev_rate);
    }
    let gain = shared.vol() * Shared::preamp_gain(eq.preamp);
    let paused = shared.paused.load(Ordering::Relaxed);
    let active = !paused && !shared.closed.load(Ordering::Relaxed);

    let ratio = file_rate as f64 / dev_rate as f64;
    let mut produced = 0usize;
    if active {
        while produced < frames {
            // resampler: advance through input frames until phase < 1
            if !state.primed {
                match pop_frame(shared, file_ch) {
                    Some((l, r)) => {
                        state.prev_l = l;
                        state.prev_r = r;
                        state.cur_l = l;
                        state.cur_r = r;
                        state.primed = true;
                    }
                    None => break,
                }
            }
            let mut need_frame = false;
            if file_rate != dev_rate || state.phase >= 1.0 {
                need_frame = true;
            }
            while state.phase >= 1.0 {
                state.phase -= 1.0;
                state.prev_l = state.cur_l;
                state.prev_r = state.cur_r;
                match pop_frame(shared, file_ch) {
                    Some((l, r)) => {
                        state.cur_l = l;
                        state.cur_r = r;
                    }
                    None => {
                        state.cur_l = state.prev_l;
                        state.cur_r = state.prev_r;
                        need_frame = false;
                        break;
                    }
                }
            }
            let _ = need_frame;

            let t = state.phase.min(1.0) as f32;
            let mut l = state.prev_l + (state.cur_l - state.prev_l) * t;
            let mut r = state.prev_r + (state.cur_r - state.prev_r) * t;
            state.phase += ratio;

            for (dl, dr) in &mut state.bands {
                l = dl.run(l);
                r = dr.run(r);
            }
            l *= gain;
            r *= gain;
            shared.push_analyser((l + r) * 0.5);

            let base = produced * dev_ch;
            match dev_ch {
                1 => out[base] = (l + r) * 0.5,
                2 => {
                    out[base] = l;
                    out[base + 1] = r;
                }
                n => {
                    for c in 0..n {
                        out[base + c] = match c {
                            0 => l,
                            1 => r,
                            _ => (l + r) * 0.5,
                        };
                    }
                }
            }
            produced += 1;
            if state.phase < 1.0 {
                // the interpolated frame was consumed; next output reuses the same input pair
            } else {
                // phase will roll over on the next iteration
            }
        }
    }

    // silence for anything unfilled
    for i in (produced * dev_ch)..out.len() {
        out[i] = 0.0;
    }
    if produced > 0 {
        shared.consumed.fetch_add(produced as u64, Ordering::Relaxed);
    }
    let _ = file_ch;
}

// ------------------------------------------------- stub (non-windows output) ---

// Consumes the queue in real time so position, EOF and the analyser all work
// without a real audio device. Output is discarded.
#[cfg(not(windows))]
fn stub_loop(shared: Arc<Shared>) {
    loop {
        if shared.closed.load(Ordering::Relaxed) && shared.queue.is_empty() {
            return;
        }
        if shared.paused.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let rate = shared.file_rate.load(Ordering::Relaxed).max(1) as usize;
        let file_ch = shared.file_channels.load(Ordering::Relaxed).max(1) as usize;
        let frames_per_tick = (rate / 50).max(64); // 20 ms
        let eq = shared.eq_snapshot();
        let gain = shared.vol() * Shared::preamp_gain(eq.preamp);
        let t0 = Instant::now();
        let mut frames = 0usize;
        for _ in 0..frames_per_tick {
            if shared.paused.load(Ordering::Relaxed) {
                break;
            }
            if file_ch == 1 {
                match shared.queue.pop() {
                    Some(s) => {
                        let v = s * gain;
                        shared.push_analyser(v);
                        frames += 1;
                    }
                    None => break,
                }
            } else {
                let l = shared.queue.pop();
                let r = shared.queue.pop();
                match (l, r) {
                    (Some(l), Some(r)) => {
                        if file_ch > 2 {
                            for _ in 2..file_ch {
                                let _ = shared.queue.pop();
                            }
                        }
                        shared.push_analyser((l + r) * 0.5 * gain);
                        frames += 1;
                    }
                    _ => break,
                }
            }
        }
        if frames > 0 {
            shared.consumed.fetch_add(frames as u64, Ordering::Relaxed);
        }
        let spent = t0.elapsed();
        let target = Duration::from_millis(20);
        if spent < target {
            std::thread::sleep(target - spent);
        }
    }
}
