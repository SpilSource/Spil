use crate::{render::Renderer, routes::Mix, unavailable};
use cpal::traits::{DeviceTrait, StreamTrait};
use spil_media::Audio;
use spil_platform::PlatformError;
use std::sync::{
    Arc,
    mpsc::{self, SyncSender},
};
use std::time::{Duration, Instant};

type Signal = SyncSender<Result<(), cpal::Error>>;

pub(crate) fn play(
    devices: &[cpal::Device],
    plan: &[(usize, Mix)],
    audio: &Arc<Audio>,
) -> Result<(), PlatformError> {
    let length = Duration::from_secs_f64((audio.stereo.len() / 2) as f64 / audio.rate as f64);
    run(
        plan,
        |index, mix, tx| {
            let device = &devices[index];
            let config = device
                .default_output_config()
                .map_err(unavailable)?
                .config();
            if config.sample_rate == 0
                || config.channels == 0
                || (mix.rear > 0. && config.channels != 4)
            {
                return Err(PlatformError::Unavailable(
                    "invalid audio output configuration".into(),
                ));
            }
            let mut renderer = Renderer::new(
                Arc::clone(audio),
                mix,
                usize::from(config.channels),
                config.sample_rate,
            );
            let error = tx.clone();
            let mut drained = false;
            // Both shared-mode WASAPI and PipeWire accept interleaved f32.
            device
                .build_output_stream(
                    config,
                    move |out: &mut [f32], info| {
                        if drained {
                            out.fill(0.);
                        } else if renderer.render(out, info.timestamp()) {
                            drained = true;
                            let _ = tx.try_send(Ok(()));
                        }
                    },
                    move |e| {
                        let _ = error.try_send(Err(e));
                    },
                    Some(Duration::from_secs(2)),
                )
                .map_err(unavailable)
        },
        |stream| stream.play().map_err(unavailable),
        length + Duration::from_secs(5),
    )
}

fn run<S>(
    plan: &[(usize, Mix)],
    mut open: impl FnMut(usize, Mix, Signal) -> Result<S, PlatformError>,
    start: impl Fn(&S) -> Result<(), PlatformError>,
    timeout: Duration,
) -> Result<(), PlatformError> {
    // Keep callbacks, completion channel and stream owners local to one
    // invocation. Build all outputs before starting the first one.
    let (tx, rx) = mpsc::sync_channel(plan.len());
    let mut streams = Vec::with_capacity(plan.len());
    for &(index, mix) in plan {
        streams.push(open(index, mix, tx.clone())?);
    }
    drop(tx);
    let deadline = Instant::now() + timeout;
    for stream in &streams {
        start(stream)?;
    }
    for _ in &streams {
        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| PlatformError::Unavailable("audio output stopped responding".into()))?
            .map_err(unavailable)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ducked;
    use std::cell::Cell;

    #[derive(PartialEq, Copy, Clone)]
    enum Failure {
        Open,
        Start,
        Callback,
        Timeout,
        None,
    }

    #[test]
    fn consecutive_segments_drop_both_handles_and_restore_voice_on_every_exit() {
        let level = Cell::new(0.8);
        let mix = Mix {
            front: 1.,
            rear: 0.,
        };
        let plan = [(0, mix), (1, mix)];
        for failure in [
            Failure::None,
            Failure::Open,
            Failure::Start,
            Failure::Callback,
            Failure::Timeout,
            Failure::None,
        ]
        .into_iter()
        .cycle()
        .take(120)
        {
            // A standalone 8 kHz, mono PCM16 WAV, decoded afresh as it is
            // for each live segment (including those after a failed output).
            let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\
                        \x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\x40";
            let segment = Arc::new(spil_media::decode(wav).unwrap());
            let starts = Cell::new(0);
            let error = || PlatformError::Unavailable("device lost".into());
            let result = ducked(
                || Ok(level.get()),
                |v| {
                    level.set(v);
                    Ok(())
                },
                || {
                    run(
                        &plan,
                        |index, mix, tx| {
                            if failure == Failure::Open && index == 1 {
                                return Err(error());
                            }
                            Ok((
                                index,
                                tx,
                                Renderer::new(Arc::clone(&segment), mix, 2, 48000),
                            ))
                        },
                        |(index, tx, _)| {
                            assert_eq!(level.get(), 0.2);
                            assert_eq!(Arc::strong_count(&segment), 3);
                            starts.set(starts.get() + 1);
                            match (*index, failure) {
                                (1, Failure::Start) => return Err(error()),
                                (1, Failure::Callback) => tx
                                    .try_send(Err(cpal::ErrorKind::DeviceNotAvailable.into()))
                                    .unwrap(),
                                (1, Failure::Timeout) => (),
                                _ => tx.try_send(Ok(())).unwrap(),
                            }
                            Ok(())
                        },
                        Duration::from_millis(1),
                    )
                },
            );
            assert_eq!(starts.get(), if failure == Failure::Open { 0 } else { 2 });
            assert_eq!(result.is_ok(), failure == Failure::None);
            assert_eq!(Arc::strong_count(&segment), 1);
            assert_eq!(level.get(), 0.8);
        }
    }
}
