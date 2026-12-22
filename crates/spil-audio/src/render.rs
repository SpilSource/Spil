use crate::routes::Mix;
use cpal::{OutputStreamTimestamp, StreamInstant};
use spil_media::Audio;
use std::sync::Arc;
use std::time::Duration;

pub(crate) struct Renderer {
    audio: Arc<Audio>,
    mix: Mix,
    channels: usize,
    rate: u32,
    phase: u64,
    drain_at: Option<StreamInstant>,
}

impl Renderer {
    pub(crate) fn new(audio: Arc<Audio>, mix: Mix, channels: usize, rate: u32) -> Self {
        Self {
            audio,
            mix,
            channels,
            rate,
            phase: 0,
            drain_at: None,
        }
    }

    pub(crate) fn render(&mut self, out: &mut [f32], time: OutputStreamTimestamp) -> bool {
        out.fill(0.);
        if let Some(end) = self.drain_at {
            return time.callback >= end;
        }
        // Integer phase keeps the two WASAPI sample clocks independent of
        // callback size, including for non-integral ratios like 44.1/48 kHz.
        let rate = u64::from(self.rate);
        let samples = &self.audio.stereo;
        let end = (samples.len() / 2) as u64 * rate;
        for frame in out.chunks_exact_mut(self.channels) {
            if self.phase >= end {
                break;
            }
            let i = (self.phase / rate) as usize * 2;
            let fraction = (self.phase % rate) as f32 / self.rate as f32;
            let sample = |i: usize| {
                let a = samples[i];
                let b = samples.get(i + 2).copied().unwrap_or(a);
                (a + (b - a) * fraction).clamp(-1., 1.)
            };
            let (left, right) = (sample(i), sample(i + 1));
            if self.channels == 1 {
                frame[0] = (left + right) * 0.5 * self.mix.front;
            } else {
                frame[0] = left * self.mix.front;
                frame[1] = right * self.mix.front;
                if self.channels == 4 {
                    frame[2] = left * self.mix.rear;
                    frame[3] = right * self.mix.rear;
                }
            }
            self.phase += u64::from(self.audio.rate);
        }
        if self.phase >= end {
            // CPAL timestamps refer to the first frame. Dropping immediately
            // after writing the last callback truncates short sounds.
            let frames = out.len() / self.channels;
            let buffer = Duration::from_secs_f64(frames as f64 / self.rate as f64);
            self.drain_at = time.playback.checked_add(buffer);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::StreamInstant;

    fn timestamp(ms: u64) -> OutputStreamTimestamp {
        OutputStreamTimestamp {
            callback: StreamInstant::from_millis(ms),
            playback: StreamInstant::from_millis(ms + 5),
        }
    }

    fn audio() -> Arc<Audio> {
        Arc::new(Audio {
            stereo: vec![1.0, -0.5, 0., 0.5],
            rate: 1000,
        })
    }

    #[test]
    fn quad_isolates_both_pairs_and_disabled_routes() {
        for (front, rear) in [(0.25, 0.75), (0., 1.), (1., 0.)] {
            let mut r = Renderer::new(audio(), Mix { front, rear }, 4, 1000);
            let mut out = [9.; 12];
            assert!(!r.render(&mut out, timestamp(0)));
            assert_eq!(
                out,
                [
                    front,
                    -front / 2.,
                    rear,
                    -rear / 2.,
                    0.,
                    front / 2.,
                    0.,
                    rear / 2.,
                    0.,
                    0.,
                    0.,
                    0.
                ]
            );
        }
    }

    #[test]
    fn resamples_across_callbacks_and_waits_for_last_buffer_to_play() {
        let mut r = Renderer::new(
            audio(),
            Mix {
                front: 1.,
                rear: 0.,
            },
            2,
            2000,
        );
        let mut out = [9.; 4];
        assert!(!r.render(&mut out, timestamp(0)));
        assert_eq!(out, [1., -0.5, 0.5, 0.]);
        assert!(!r.render(&mut out, timestamp(1)));
        assert_eq!(out, [0., 0.5, 0., 0.5]);
        assert!(!r.render(&mut out, timestamp(6)));
        assert_eq!(out, [0.; 4]);
        assert!(r.render(&mut out, timestamp(7)));
    }

    #[test]
    fn mono_downmix_and_surround_silence() {
        let mix = Mix {
            front: 0.5,
            rear: 0.,
        };
        let mut mono = Renderer::new(audio(), mix, 1, 1000);
        let mut out = [9.; 2];
        mono.render(&mut out, timestamp(0));
        assert_eq!(out, [0.125; 2]);
        let mut surround = Renderer::new(audio(), mix, 6, 1000);
        let mut out = [9.; 6];
        surround.render(&mut out, timestamp(0));
        assert_eq!(out, [0.5, -0.25, 0., 0., 0., 0.]);
    }
}
