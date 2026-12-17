use crate::{KeyChord, PlatformError};

pub trait Input: Send + Sync {
    fn press_chord(&self, chord: &KeyChord) -> Result<(), PlatformError>;
    fn type_text(&self, text: &str) -> Result<(), PlatformError>;
}
