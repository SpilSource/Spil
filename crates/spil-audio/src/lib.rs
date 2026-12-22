//! Local dual-route soundboard playback for Spil agents.

mod render;
mod routes;
mod streams;

use cpal::traits::{DeviceTrait, HostTrait};
use spil_platform::{AudioDevice, AudioDeviceId, AudioOut, Capability, PlatformError, Playback};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub use routes::Backend;
use routes::{Node, Routes};

fn unavailable(error: cpal::Error) -> PlatformError {
    PlatformError::Unavailable(format!("audio: {error}"))
}

struct Devices {
    nodes: Vec<Node>,
    devices: Vec<cpal::Device>,
    routes: Routes,
    // Keep PipeWire initialized until all streams and devices have dropped.
    _host: cpal::Host,
}

impl Backend {
    fn devices(self) -> Result<Devices, PlatformError> {
        let name = match self {
            Self::PipeWire => "pipewire",
            Self::Wasapi => "wasapi",
        };
        let host = cpal::host_from_id(name.parse().map_err(unavailable)?).map_err(unavailable)?;
        let default = host.default_output_device().and_then(|d| d.id().ok());
        let mut nodes = Vec::new();
        let mut devices = Vec::new();
        for device in host.devices().map_err(unavailable)? {
            let (Ok(id), Ok(info)) = (device.id(), device.description()) else {
                continue;
            };
            let channels = if info.supports_output() {
                device
                    .default_output_config()
                    .map_or(0, |config| config.channels())
            } else {
                0
            };
            nodes.push(Node {
                id: id.id().to_owned(),
                name: info.name().to_owned(),
                driver: info.driver().unwrap_or_default().to_owned(),
                direction: info.direction(),
                channels,
            });
            devices.push(device);
        }
        let routes = self.routes(&nodes, default.as_ref().map(cpal::DeviceId::id));
        Ok(Devices {
            nodes,
            devices,
            routes,
            _host: host,
        })
    }
}

/// The platform supplies access to a local voice *mix* only, never mic samples.
pub trait Voice: Send + Sync {
    fn duck(
        &self,
        output: &str,
        play: &mut dyn FnMut() -> Result<(), PlatformError>,
    ) -> Result<(), PlatformError>;
}

#[derive(Debug)]
pub struct Soundboard<V> {
    backend: Backend,
    voice: Mutex<V>,
}

impl<V> Soundboard<V> {
    pub fn new(backend: Backend, voice: V) -> Self {
        Self {
            backend,
            voice: Mutex::new(voice),
        }
    }
}

impl<V: Voice> AudioOut for Soundboard<V> {
    fn routes(&self) -> Result<(bool, bool), PlatformError> {
        let routes = self.backend.devices()?.routes;
        Ok((routes.monitor.is_some(), routes.mic.is_some()))
    }

    fn list_devices(&self) -> Result<Vec<AudioDevice>, PlatformError> {
        let Devices { nodes, routes, .. } = self.backend.devices()?;
        Ok(nodes
            .into_iter()
            .enumerate()
            .filter(|(index, _)| [routes.monitor, routes.mic].contains(&Some(*index)))
            .map(|(index, node)| AudioDevice {
                id: AudioDeviceId(node.id),
                name: node.name,
                is_default: routes.monitor == Some(index),
            })
            .collect())
    }

    fn play(&self, _: &AudioDeviceId, _: &Path) -> Result<Box<dyn Playback>, PlatformError> {
        Err(PlatformError::Unsupported {
            capability: Capability::AudioOut,
        })
    }

    fn play_sound(
        &self,
        bytes: &[u8],
        monitor: f32,
        mic: f32,
        duck: bool,
    ) -> Result<(), PlatformError> {
        routes::validate(monitor, mic)?;
        if monitor == 0. && mic == 0. {
            return Ok(());
        }
        let audio = Arc::new(
            spil_media::decode(bytes).map_err(|e| PlatformError::InvalidArgument(e.to_string()))?,
        );
        let devices = self.backend.devices()?;
        let plan = devices.routes.plan(monitor, mic)?;
        let mut play = || streams::play(&devices.devices, &plan, &audio);
        if duck
            && mic > 0.
            && let Some(index) = devices.routes.mic
        {
            // No overlapping save/restore pairs on the same local mixer.
            let voice = self
                .voice
                .try_lock()
                .map_err(|_| PlatformError::Unavailable("voice mixer busy".into()))?;
            voice.duck(&devices.nodes[index].id, &mut play)
        } else {
            play()
        }
    }
}

/// Scope attenuation to a stable, platform-selected voice stream. Preserve
/// user changes made during playback, including mute-by-volume.
pub fn ducked(
    read: impl Fn() -> Result<f32, PlatformError>,
    write: impl Fn(f32) -> Result<(), PlatformError>,
    play: impl FnOnce() -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    struct Restore<'a> {
        write: &'a dyn Fn(f32) -> Result<(), PlatformError>,
        level: Option<f32>,
    }

    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            if let Some(level) = self.level {
                let _ = (self.write)(level);
            }
        }
    }

    let level = read()?;
    if !(0.0..=1.0).contains(&level) {
        return Err(PlatformError::Unavailable("invalid voice mix level".into()));
    }
    write(level * 0.25)?;
    let mut restore = Restore {
        write: &write,
        level: Some(level),
    };
    let lowered = read()?;
    let result = play();
    if read()? == lowered {
        write(level)?;
    }
    restore.level = None;
    result
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct NoVoice;
    impl Voice for NoVoice {
        fn duck(
            &self,
            _: &str,
            _: &mut dyn FnMut() -> Result<(), PlatformError>,
        ) -> Result<(), PlatformError> {
            panic!("disabled routes must not touch the voice mix")
        }
    }

    #[test]
    fn disabled_and_invalid_requests_never_touch_the_backend() {
        let board = Soundboard::new(Backend::Wasapi, NoVoice);
        assert!(board.play_sound(&[], 0., 0., true).is_ok());
        assert!(matches!(
            board.play_sound(&[], -1., 0., false),
            Err(PlatformError::InvalidArgument(_))
        ));
        assert!(matches!(
            board.play_sound(b"not audio", 1., 0., false),
            Err(PlatformError::InvalidArgument(_))
        ));
    }

    #[test]
    fn attenuates_voice_and_restores_after_playback_failure() {
        let level = Cell::new(0.8);
        let result = ducked(
            || Ok(level.get()),
            |v| {
                level.set(v);
                Ok(())
            },
            || {
                assert_eq!(level.get(), 0.2);
                Err(PlatformError::Unavailable("unplugged".into()))
            },
        );
        assert!(result.is_err());
        assert_eq!(level.get(), 0.8);
    }

    #[test]
    fn restores_even_if_the_mixer_fails_after_attenuation() {
        let level = Cell::new(0.8);
        let reads = Cell::new(0);
        let result = ducked(
            || {
                reads.set(reads.get() + 1);
                if reads.get() == 2 {
                    Err(PlatformError::Unavailable("mixer busy".into()))
                } else {
                    Ok(level.get())
                }
            },
            |v| {
                level.set(v);
                Ok(())
            },
            || Ok(()),
        );
        assert!(result.is_err());
        assert_eq!(level.get(), 0.8);
    }

    #[test]
    fn unwinding_callback_does_not_leave_voice_quiet() {
        let level = Cell::new(0.8);
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ducked(
                || Ok(level.get()),
                |v| {
                    level.set(v);
                    Ok(())
                },
                || panic!("driver panic"),
            );
        }));
        assert!(caught.is_err());
        assert_eq!(level.get(), 0.8);
    }

    #[test]
    fn respects_a_local_change_during_ducking() {
        let level = Cell::new(1.0);
        let result = ducked(
            || Ok(level.get()),
            |v| {
                level.set(v);
                Ok(())
            },
            || {
                assert_eq!(level.get(), 0.25);
                level.set(0.0);
                Ok(())
            },
        );
        assert!(result.is_ok());
        assert_eq!(level.get(), 0.0);
    }
}
