use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::locked;
use crate::{Input, KeyChord, Media, PlatformError, Volume};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputEvent {
    Chord(KeyChord),
    Text(String),
}

#[derive(Debug, Clone, Default)]
pub struct FakeInput {
    events: Arc<Mutex<Vec<InputEvent>>>,
}

impl FakeInput {
    #[must_use]
    pub fn events(&self) -> Vec<InputEvent> {
        locked(&self.events).clone()
    }
}

impl Input for FakeInput {
    fn press_chord(&self, chord: &KeyChord) -> Result<(), PlatformError> {
        locked(&self.events).push(InputEvent::Chord(chord.clone()));
        Ok(())
    }

    fn type_text(&self, text: &str) -> Result<(), PlatformError> {
        locked(&self.events).push(InputEvent::Text(text.to_owned()));
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
    Stop,
}

#[derive(Debug, Clone, Default)]
pub struct FakeMedia {
    actions: Arc<Mutex<Vec<MediaAction>>>,
}

impl FakeMedia {
    #[must_use]
    pub fn actions(&self) -> Vec<MediaAction> {
        locked(&self.actions).clone()
    }

    fn record(&self, action: MediaAction) -> Result<(), PlatformError> {
        locked(&self.actions).push(action);
        Ok(())
    }
}

impl Media for FakeMedia {
    fn play_pause(&self) -> Result<(), PlatformError> {
        self.record(MediaAction::PlayPause)
    }

    fn next(&self) -> Result<(), PlatformError> {
        self.record(MediaAction::Next)
    }

    fn previous(&self) -> Result<(), PlatformError> {
        self.record(MediaAction::Previous)
    }

    fn stop(&self) -> Result<(), PlatformError> {
        self.record(MediaAction::Stop)
    }
}

#[derive(Debug, Clone)]
struct VolumeState {
    level: f32,
    muted: bool,
}

#[derive(Debug, Clone)]
pub struct FakeVolume {
    state: Arc<Mutex<VolumeState>>,
    apps: Arc<Mutex<BTreeMap<String, VolumeState>>>,
}

impl Default for FakeVolume {
    fn default() -> Self {
        Self {
            apps: Arc::default(),
            state: Arc::new(Mutex::new(VolumeState {
                level: 0.5,
                muted: false,
            })),
        }
    }
}

impl Volume for FakeVolume {
    fn supports_app_volume(&self) -> bool {
        true
    }

    fn set_app_volume(&self, app: &str, level: f32) -> Result<(), PlatformError> {
        if !(0.0..=1.0).contains(&level) {
            return Err(PlatformError::InvalidArgument("invalid volume".into()));
        }
        locked(&self.apps)
            .entry(app.into())
            .or_insert(VolumeState {
                level: 1.0,
                muted: false,
            })
            .level = level;
        Ok(())
    }

    fn set_app_muted(&self, app: &str, muted: bool) -> Result<(), PlatformError> {
        locked(&self.apps)
            .entry(app.into())
            .or_insert(VolumeState {
                level: 1.0,
                muted: false,
            })
            .muted = muted;
        Ok(())
    }

    fn volume(&self) -> Result<f32, PlatformError> {
        Ok(locked(&self.state).level)
    }

    fn set_volume(&self, level: f32) -> Result<(), PlatformError> {
        if !(0.0..=1.0).contains(&level) {
            return Err(PlatformError::InvalidArgument(format!(
                "volume {level} is outside 0.0..=1.0"
            )));
        }
        locked(&self.state).level = level;
        Ok(())
    }

    fn is_muted(&self) -> Result<bool, PlatformError> {
        Ok(locked(&self.state).muted)
    }

    fn set_muted(&self, muted: bool) -> Result<(), PlatformError> {
        locked(&self.state).muted = muted;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, KeyChord, Modifier};

    #[test]
    fn app_mixer_does_not_change_master() {
        let mixer = FakeVolume::default();
        assert!(mixer.supports_app_volume());
        mixer.set_app_volume("music", 0.25).unwrap();
        mixer.set_app_muted("music", true).unwrap();
        assert!(mixer.set_app_volume("music", f32::NAN).is_err());
        assert_eq!(locked(&mixer.apps)["music"].level, 0.25);
        assert!(locked(&mixer.apps)["music"].muted);
        assert_eq!(mixer.volume().unwrap(), 0.5);
        assert!(!mixer.is_muted().unwrap());
    }

    #[test]
    fn input_records_events_in_order() {
        let input = FakeInput::default();
        let chord = KeyChord::new(Key::Char('c')).with_modifier(Modifier::Ctrl);
        input.press_chord(&chord).unwrap();
        input.type_text("abc").unwrap();
        assert_eq!(
            input.events(),
            vec![InputEvent::Chord(chord), InputEvent::Text("abc".into())]
        );
    }

    #[test]
    fn media_records_actions() {
        let media = FakeMedia::default();
        media.play_pause().unwrap();
        media.next().unwrap();
        media.previous().unwrap();
        Media::stop(&media).unwrap();
        assert_eq!(
            media.actions(),
            vec![
                MediaAction::PlayPause,
                MediaAction::Next,
                MediaAction::Previous,
                MediaAction::Stop
            ]
        );
    }

    #[test]
    fn volume_is_stateful_and_validates_range() {
        let volume = FakeVolume::default();
        volume.set_volume(0.25).unwrap();
        assert!((volume.volume().unwrap() - 0.25).abs() < f32::EPSILON);
        for bad in [-0.1, 1.1, f32::NAN] {
            assert!(matches!(
                volume.set_volume(bad),
                Err(PlatformError::InvalidArgument(_))
            ));
        }
        assert!((volume.volume().unwrap() - 0.25).abs() < f32::EPSILON);
        for edge in [0.0, 1.0] {
            volume.set_volume(edge).unwrap();
            assert!((volume.volume().unwrap() - edge).abs() < f32::EPSILON);
        }
        assert!(!volume.is_muted().unwrap());
        volume.set_muted(true).unwrap();
        assert!(volume.is_muted().unwrap());
    }
}
