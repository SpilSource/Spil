use crate::{api::devices::DeviceInfo, config::Revision};
use spil_protocol::{AssetHash, ControlContent};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, Weak},
};

/// One strong reference per active surface. Dropping the connection or
/// replacing the frame immediately retires its previous asset permissions.
#[derive(Debug)]
pub(super) struct FrameAssets {
    device: DeviceInfo,
    revision: Weak<Revision>,
    hashes: BTreeSet<AssetHash>,
}

#[derive(Debug, Default)]
pub(crate) struct Grants(Mutex<Vec<Weak<FrameAssets>>>);

impl Grants {
    pub(super) fn publish(
        &self,
        device: &DeviceInfo,
        revision: &Arc<Revision>,
        controls: &[ControlContent],
    ) -> Option<Arc<FrameAssets>> {
        let hashes = controls
            .iter()
            .filter_map(|content| match content {
                ControlContent::Bitmap { asset } => Some(*asset),
                ControlContent::Rich(button) => button.icon.as_ref()?.parse().ok(),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        if hashes.is_empty() {
            return None;
        }
        let frame = Arc::new(FrameAssets {
            device: device.clone(),
            revision: Arc::downgrade(revision),
            hashes,
        });
        let mut active = self.0.lock().ok()?;
        active.retain(|f| f.strong_count() != 0);
        active.push(Arc::downgrade(&frame));
        Some(frame)
    }

    pub(crate) fn allows(
        &self,
        device: &DeviceInfo,
        revision: &Arc<Revision>,
        hash: AssetHash,
    ) -> bool {
        self.0.lock().is_ok_and(|active| {
            active.iter().filter_map(Weak::upgrade).any(|frame| {
                frame.device.id == device.id
                    && frame.device.profiles == device.profiles
                    && frame.device.buttons == device.buttons
                    && frame.revision.ptr_eq(&Arc::downgrade(revision))
                    && frame.hashes.contains(&hash)
            })
        })
    }
}
