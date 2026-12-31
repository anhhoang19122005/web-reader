//! Synthesised background sounds, ported from web/src/lib/ambient-audio.ts.

use std::{
    f32::consts::TAU,
    num::NonZero,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, SampleRate, Source};

const RATE: u32 = 44_100;
const SECONDS: usize = 12;

/// Dropping this stops the sound.
pub struct Ambient {
    device: MixerDeviceSink,
    sound: String,
    /// Wanted gain of the audible loop, as `f32` bits.
    level: Arc<AtomicU32>,
}

impl Ambient {
    pub fn start(sound: &str) -> Result<Self, String> {
        let mut device = DeviceSinkBuilder::open_default_sink()
            .map_err(|_| "Không mở được loa để phát âm nền.")?;
        device.log_on_drop(false);
        let level = play(&device, sound);
        Ok(Self {
            device,
            sound: sound.into(),
            level,
        })
    }

    /// Changing the sound crossfades; speech ducks the volume to 30%.
    pub fn update(&mut self, sound: &str, volume: f64, speaking: bool) {
        if self.sound != sound {
            self.level.store(ENDED, Ordering::Relaxed);
            self.level = play(&self.device, sound);
            self.sound = sound.into();
        }
        let level = volume as f32 * if speaking { 0.3 } else { 1.0 };
        self.level.store(level.to_bits(), Ordering::Relaxed);
    }
}

/// Marks a loop that fades out and then ends.
const ENDED: u32 = u32::MAX;

fn play(device: &MixerDeviceSink, sound: &str) -> Arc<AtomicU32> {
    let level = Arc::new(AtomicU32::new(0));
    let (mixer, sound, wanted) = (device.mixer().clone(), sound.to_owned(), level.clone());
    // Making twelve seconds of noise takes longer than a frame.
    thread::spawn(move || {
        mixer.add(Loop {
            samples: synthesise(&sound),
            index: 0,
            gain: 0.0,
            wanted,
        });
    });
    level
}

struct Loop {
    samples: Vec<f32>,
    index: usize,
    gain: f32,
    wanted: Arc<AtomicU32>,
}

impl Iterator for Loop {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let wanted = self.wanted.load(Ordering::Relaxed);
        let target = if wanted == ENDED {
            0.0
        } else {
            f32::from_bits(wanted)
        };
        if wanted == ENDED && self.gain < 0.001 {
            return None;
        }
        // Falls within about 250 ms and recovers within about 800 ms.
        let seconds = if target < self.gain { 0.08 } else { 0.25 };
        self.gain += (target - self.gain) / (seconds * RATE as f32);
        let sample = self.samples[self.index];
        self.index = (self.index + 1) % self.samples.len();
        Some(sample * self.gain)
    }
}

impl Source for Loop {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        NonZero::<u16>::MIN
    }
    fn sample_rate(&self) -> SampleRate {
        NonZero::new(RATE).unwrap_or(NonZero::<u32>::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Xorshift noise in -1..1; quality beyond "sounds like noise" does not matter here.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / (u32::MAX / 2) as f32 - 1.0
    }
}

/// One seamless loop: its tail is blended into the samples that precede its start.
fn synthesise(sound: &str) -> Vec<f32> {
    let rate = RATE as f32;
    let fade = RATE as usize / 10;
    let cutoff = match sound {
        "white" => 12_000.0,
        "pink" => 8000.0,
        "fan" => 650.0,
        "rain" => 2500.0,
        "wind" => 500.0,
        "waves" => 1800.0,
        "stream" => 4000.0,
        _ => 700.0,
    };
    let smoothing = 1.0 - (-TAU * cutoff / rate).exp();
    let brown_smoothing = 1.0 - (-TAU * 100.0 / rate).exp();
    let mut noise = Noise(0x9e37_79b9);
    let mut rows: [f32; 16] = std::array::from_fn(|_| noise.next());
    let (mut brown, mut low) = (0.0, 0.0);
    let mut samples: Vec<f32> = (0..RATE as usize * SECONDS + fade)
        .map(|i| {
            let white = noise.next();
            // Voss-style octave rows, plus white noise to fill the highest octave.
            rows[(i + 1).trailing_zeros().min(15) as usize] = noise.next();
            let pink = (rows.iter().sum::<f32>() + white) / 5.0;
            brown += brown_smoothing * (white - brown);
            let phase = TAU * i as f32 / (rate * SECONDS as f32);
            let value = match sound {
                "white" => white,
                "pink" => pink,
                "fan" => pink + 0.055 * (TAU * 90.0 * (i as f32 / rate)).sin(),
                "rain" => white * (0.85 + 0.1 * (phase * 4.0).sin()),
                "wind" => pink * (0.6 + 0.25 * phase.sin() + 0.1 * (phase * 3.0).sin()),
                "waves" => {
                    let swell = ((1.0 - (phase * 2.0).cos()) / 2.0).powi(2);
                    (pink * 0.65 + white * 0.35) * (0.25 + 0.75 * swell)
                }
                "stream" => {
                    (white * 0.65 + pink * 0.35)
                        * (0.8 + 0.12 * (phase * 19.0).sin() + 0.08 * (phase * 43.0).sin())
                }
                _ => brown * 4.0,
            };
            low += smoothing * (value - low);
            low
        })
        .collect();
    let mean = samples.iter().sum::<f32>() / samples.len() as f32;
    let tail = samples.len() - fade;
    for i in 0..fade {
        let mix = i as f32 / (fade - 1) as f32;
        samples[tail + i] = samples[tail + i] * (1.0 - mix) + samples[i] * mix;
    }
    samples.drain(..fade);
    let (mut energy, mut peak) = (0.0_f32, 0.0_f32);
    for sample in &mut samples {
        *sample -= mean;
        energy += *sample * *sample;
        peak = peak.max(sample.abs());
    }
    let level = (energy / samples.len() as f32).sqrt();
    let scale = (0.16 / level.max(1e-8)).min(0.8 / peak.max(1e-8));
    samples.iter_mut().for_each(|sample| *sample *= scale);
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_and_loops_without_a_click() {
        for (sound, _) in crate::prefs::SOUNDS {
            let samples = synthesise(sound);
            assert_eq!(samples.len(), RATE as usize * SECONDS);
            let level = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
            assert!(level > 0.05 && level < 0.2, "{sound}: {level}");
            assert!(samples.iter().all(|sample| sample.abs() <= 0.81), "{sound}");
            // The seam must not jump more than neighbouring samples do.
            let largest = samples
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(seam <= largest, "{sound}: {seam} > {largest}");
        }
    }

    #[test]
    fn an_ended_loop_fades_out() {
        let wanted = Arc::new(AtomicU32::new(1.0_f32.to_bits()));
        let mut source = Loop {
            samples: vec![1.0; 8],
            index: 0,
            gain: 1.0,
            wanted: wanted.clone(),
        };
        assert!(source.next().unwrap() > 0.99);
        wanted.store(ENDED, Ordering::Relaxed);
        assert!(source.count() < RATE as usize);
    }
}
