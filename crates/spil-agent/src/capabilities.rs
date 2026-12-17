use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;
use spil_platform::{Capability, CapabilitySet};

/// Which capabilities the current host supports, ready to print.
#[derive(Debug, Serialize)]
pub(crate) struct CapabilityReport<'a> {
    platform: &'a str,
    capabilities: BTreeMap<Capability, bool>,
}

impl<'a> CapabilityReport<'a> {
    pub(crate) fn new(platform: &'a str, supported: &CapabilitySet) -> Self {
        let capabilities = Capability::ALL
            .into_iter()
            .map(|capability| (capability, supported.contains(capability)))
            .collect();
        Self {
            platform,
            capabilities,
        }
    }

    pub(crate) fn to_human(&self) -> String {
        let mut text = format!("platform: {}\n", self.platform);
        for (capability, supported) in &self.capabilities {
            let state = if *supported {
                "supported"
            } else {
                "unsupported"
            };
            let _ = writeln!(text, "{capability}: {state}");
        }
        text
    }

    pub(crate) fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use spil_platform::{Capability, CapabilitySet};

    use super::*;

    fn set(items: &[Capability]) -> CapabilitySet {
        items.iter().copied().collect()
    }

    #[test]
    fn human_output_lists_every_capability() {
        let report = CapabilityReport::new("linux", &set(&[Capability::Shell, Capability::Paths]));
        let text = report.to_human();
        assert_eq!(text.lines().next(), Some("platform: linux"));
        assert!(text.contains("shell: supported\n"));
        assert!(text.contains("paths: supported\n"));
        assert!(text.contains("audio_out: unsupported\n"));
        assert_eq!(text.lines().count(), 1 + Capability::ALL.len());
    }

    #[test]
    fn json_output_maps_names_to_support() {
        let report = CapabilityReport::new("macos", &CapabilitySet::empty());
        let value: serde_json::Value = serde_json::from_str(&report.to_json().unwrap()).unwrap();
        assert_eq!(value["platform"], "macos");
        assert_eq!(value["capabilities"]["tray"], false);
        assert_eq!(
            value["capabilities"].as_object().unwrap().len(),
            Capability::ALL.len()
        );
    }

    #[test]
    fn json_marks_supported_capabilities() {
        let report = CapabilityReport::new("linux", &set(&[Capability::Notify]));
        let value: serde_json::Value = serde_json::from_str(&report.to_json().unwrap()).unwrap();
        assert_eq!(value["capabilities"]["notify"], true);
    }
}
