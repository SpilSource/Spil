//! Adapt the hub's resolved semantic controls to a surface's display.

mod bitmap;
mod glyphs;

use spil_protocol::render::{Activity, Tone};
use spil_protocol::{ControlContent, DisplayTier, ErrorObject, RichButton};

pub(super) fn adapt(
    content: ControlContent,
    tier: DisplayTier,
    store: Option<&spil_assets::Store>,
) -> Result<ControlContent, ErrorObject> {
    Ok(match (tier, content) {
        (DisplayTier::None, _) | (_, ControlContent::Clear) => ControlContent::Clear,
        (DisplayTier::Rich, content) => content,
        (DisplayTier::Led, ControlContent::Rich(button)) => ControlContent::Led {
            on: button.available
                && match button.activity {
                    Activity::Idle => button.active,
                    Activity::Pending | Activity::Done => true,
                    Activity::Failed => false,
                },
        },
        (DisplayTier::RgbLed, ControlContent::Rich(button)) => ControlContent::RgbLed {
            rgb: light(&button),
        },
        (DisplayTier::Bitmap { w, h }, ControlContent::Rich(button)) => {
            if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
                return Err(ErrorObject::invalid_params(
                    "bitmap dimensions must be 1..=256",
                ));
            }
            let store = store.ok_or_else(|| ErrorObject::internal("bitmap store unavailable"))?;
            let asset = bitmap::render(&button, w.into(), h.into(), store)?;
            ControlContent::Bitmap { asset }
        }
        _ => return Err(ErrorObject::internal("expected semantic button content")),
    })
}

// Match the dark deck's semantic colours.
fn colour(tone: Tone) -> [u8; 3] {
    match tone {
        Tone::Neutral => [178, 179, 193],
        Tone::Accent => [183, 164, 255],
        Tone::Positive => [117, 227, 180],
        Tone::Warning => [255, 203, 113],
        Tone::Danger => [255, 136, 132],
    }
}

fn light(button: &RichButton) -> [u8; 3] {
    if !button.available {
        return [0; 3];
    }
    match button.activity {
        Activity::Pending => colour(Tone::Warning),
        Activity::Done => colour(Tone::Positive),
        Activity::Failed => colour(Tone::Danger),
        Activity::Idle if button.active => colour(button.tone),
        Activity::Idle => colour(button.tone).map(|c| c / 4),
    }
}

#[cfg(test)]
mod tests;
