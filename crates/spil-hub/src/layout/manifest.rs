use super::{navigation::Navigation, render::Frame};
use spil_model::config::Config;
use spil_protocol::{
    ControlContent, RichButton, SurfaceDecl,
    render::{Activity, Tone},
};

impl Frame {
    /// Project only visible page/dock placements. An opaque, client-supplied
    /// control ID can never grant access to another page or hidden button.
    pub(super) fn project(
        &mut self,
        config: &Config,
        nav: &Navigation,
        device: &str,
        manifest: &SurfaceDecl,
        sheet: &mut usize,
    ) {
        let capacity = manifest.controls.len();
        let controls = std::mem::take(&mut self.controls);
        let bindings = std::mem::take(&mut self.bindings);
        let explicit = config
            .surfaces
            .select(device, &manifest.kind)
            .and_then(|l| l.pages.get(nav.page()));
        let mut copy = |dest, source| {
            if let Some(content) = controls.get(&source) {
                self.controls.insert(dest, content.clone());
            }
            if let Some(id) = bindings.get(&source) {
                self.bindings.insert(dest, id.clone());
            }
        };
        if let Some(mapping) = explicit {
            *sheet = 0;
            let Some(page) = config.pages.get(nav.page()) else {
                return;
            };
            let dock = config
                .profiles
                .get(nav.profile())
                .and_then(|p| p.dock.as_ref())
                .and_then(|id| config.pages.get(id));
            let offset = usize::from(self.info.cols * self.info.rows);
            for (dest, key) in manifest.controls.iter().enumerate() {
                let Some(id) = mapping.get(key.id.as_str()) else {
                    continue;
                };
                for (page, start, cols) in [
                    (Some(page), 0, self.info.cols),
                    (dock, offset, self.info.dock_cols),
                ] {
                    if let Some(item) =
                        page.and_then(|p| p.placements.iter().find(|p| p.button == *id))
                    {
                        copy(dest, start + usize::from(item.at.row * cols + item.at.col));
                        break;
                    }
                }
            }
            return;
        }
        let count = controls.len();
        let slots = if count > capacity && capacity > 1 {
            capacity - 1
        } else {
            capacity
        };
        self.sheets = count.div_ceil(slots).max(1);
        *sheet %= self.sheets;
        for (dest, source) in controls.keys().skip(*sheet * slots).take(slots).enumerate() {
            copy(dest, *source);
        }
        if self.sheets > 1 {
            self.info
                .title
                .push_str(&format!(" · {}/{}", *sheet + 1, self.sheets));
            if capacity > 1 {
                self.more = Some(slots);
                self.controls.insert(
                    slots,
                    ControlContent::Rich(RichButton {
                        label: format!("More · {}/{}", *sheet + 1, self.sheets),
                        icon: None,
                        tone: Tone::Accent,
                        active: false,
                        available: true,
                        activity: Activity::Idle,
                    }),
                );
            }
        }
    }
}
