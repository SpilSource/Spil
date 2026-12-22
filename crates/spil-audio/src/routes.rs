use cpal::DeviceDirection;
use spil_platform::PlatformError;

#[derive(Debug, Copy, Clone)]
pub enum Backend {
    PipeWire,
    Wasapi,
}

pub(crate) struct Node {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub direction: DeviceDirection,
    pub channels: u16,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Routes {
    pub monitor: Option<usize>,
    pub mic: Option<usize>,
    quad: bool,
}

#[derive(Debug, PartialEq, Copy, Clone)]
pub(crate) struct Mix {
    pub front: f32,
    pub rear: f32,
}

impl Backend {
    pub(crate) fn routes(self, nodes: &[Node], default: Option<&str>) -> Routes {
        let unique = |matches: &dyn Fn(&Node) -> bool| {
            let mut ids = nodes.iter().enumerate().filter(|(_, n)| matches(n));
            let (index, _) = ids.next()?;
            ids.next().is_none().then_some(index)
        };
        let output = unique(&|n| {
            Some(n.id.as_str()) == default
                && n.direction == DeviceDirection::Output
                && n.channels > 0
        });
        match self {
            Self::Wasapi => {
                let cable = unique(&|n| {
                    n.direction == DeviceDirection::Output
                        && n.channels > 0
                        && (n
                            .name
                            .eq_ignore_ascii_case("CABLE Input (VB-Audio Virtual Cable)")
                            || n.name.eq_ignore_ascii_case("CABLE Input")
                                && n.driver.eq_ignore_ascii_case("VB-Audio Virtual Cable"))
                });
                let monitor = output.filter(|&i| {
                    !nodes[i]
                        .name
                        .to_ascii_lowercase()
                        .contains("vb-audio virtual cable")
                        && !nodes[i]
                            .driver
                            .eq_ignore_ascii_case("VB-Audio Virtual Cable")
                });
                Routes {
                    monitor,
                    mic: cable,
                    quad: false,
                }
            }
            Self::PipeWire => {
                // CPAL reports PipeWire sinks as Duplex, including a synthetic
                // sink_default even if only a source is connected.
                let sink = nodes.iter().any(|n| {
                    n.direction == DeviceDirection::Duplex
                        && !matches!(n.id.as_str(), "sink_default" | "spil-soundboard")
                });
                let has = |id: &str, direction| {
                    unique(&|n| n.id == id && n.direction == direction).is_some()
                };
                if !nodes.iter().any(|n| n.id == "spil-soundboard") {
                    return Routes {
                        monitor: output.filter(|_| sink),
                        ..Routes::default()
                    };
                }
                let board = unique(&|n| {
                    n.id == "spil-soundboard"
                        && n.direction == DeviceDirection::Duplex
                        && n.channels == 4
                });
                Routes {
                    monitor: board.filter(|_| {
                        sink && has("spil-listen", DeviceDirection::Input)
                            && has("spil-monitor", DeviceDirection::Output)
                    }),
                    mic: board.filter(|_| {
                        has("spil-feed", DeviceDirection::Input)
                            && has("spil-mic", DeviceDirection::Input)
                    }),
                    quad: true,
                }
            }
        }
    }
}

pub(crate) fn validate(monitor: f32, mic: f32) -> Result<(), PlatformError> {
    if [monitor, mic].iter().all(|gain| (0.0..=1.0).contains(gain)) {
        Ok(())
    } else {
        Err(PlatformError::InvalidArgument(
            "audio gains must be in 0..=1".into(),
        ))
    }
}

impl Routes {
    pub(crate) fn plan(&self, monitor: f32, mic: f32) -> Result<Vec<(usize, Mix)>, PlatformError> {
        validate(monitor, mic)?;
        let mut streams = Vec::new();
        if mic > 0. && self.mic.is_none() {
            return Err(PlatformError::Unavailable(
                "virtual microphone unavailable: check the Spil PipeWire graph or install VB-CABLE on Windows (https://vb-audio.com/Cable/)".into(),
            ));
        }
        if monitor > 0. {
            let id = self
                .monitor
                .ok_or_else(|| PlatformError::Unavailable("no default monitor output".into()))?;
            streams.push((
                id,
                Mix {
                    front: monitor,
                    rear: if self.quad { mic } else { 0. },
                },
            ));
        }
        if mic > 0.
            && let Some(id) = self.mic
        {
            if !self.quad {
                streams.push((
                    id,
                    Mix {
                        front: mic,
                        rear: 0.,
                    },
                ));
            } else if monitor == 0. {
                streams.push((
                    id,
                    Mix {
                        front: 0.,
                        rear: mic,
                    },
                ));
            }
        }
        Ok(streams)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use DeviceDirection::{Duplex, Input, Output};

    fn node(id: &str, direction: DeviceDirection) -> Node {
        Node {
            id: id.into(),
            name: id.into(),
            driver: String::new(),
            direction,
            channels: 2,
        }
    }

    #[test]
    fn pipewire_uses_one_quad_stream_and_checks_each_leg() {
        let mut nodes = [
            node("alsa_output.usb", Duplex),
            node("spil-soundboard", Duplex),
            node("spil-listen", Input),
            node("spil-monitor", Output),
            node("spil-feed", Input),
            node("spil-mic", Input),
        ];
        nodes[1].channels = 4;
        let routes = Backend::PipeWire.routes(&nodes, Some("output_default"));
        assert_eq!(
            routes.plan(0.25, 0.75).unwrap(),
            [(
                1,
                Mix {
                    front: 0.25,
                    rear: 0.75
                }
            )]
        );
        assert_eq!(
            routes.plan(0.0, 0.5).unwrap(),
            [(
                1,
                Mix {
                    front: 0.0,
                    rear: 0.5
                }
            )]
        );
        assert_eq!(Backend::PipeWire.routes(&nodes[..5], None).mic, None);
        assert_eq!(Backend::PipeWire.routes(&nodes[1..], None).monitor, None);
        nodes[1].channels = 2;
        assert_eq!(Backend::PipeWire.routes(&nodes, None).mic, None);
    }

    #[test]
    fn pipewire_allows_plain_monitor_before_setup_but_not_synthetic_sinks_alone() {
        let nodes = [
            node("output_default", Output),
            node("sink_default", Duplex),
            node("alsa_output.usb", Duplex),
        ];
        let routes = |n| Backend::PipeWire.routes(&nodes[..n], Some("output_default"));
        assert_eq!(
            routes(3),
            Routes {
                monitor: Some(0),
                ..Routes::default()
            }
        );
        assert_eq!(routes(2), Routes::default());
    }

    #[test]
    fn windows_uses_only_the_render_side_and_never_monitors_the_cable() {
        let nodes = [
            node("Speakers", Output),
            node("CABLE Output (VB-Audio Virtual Cable)", Input),
            node("CABLE Input (VB-Audio Virtual Cable)", Output),
            node("CABLE In 16ch (VB-Audio Virtual Cable)", Output),
        ];
        let routes = Backend::Wasapi.routes(&nodes, Some("Speakers"));
        assert_eq!(
            routes.plan(0.4, 0.9).unwrap(),
            [
                (
                    0,
                    Mix {
                        front: 0.4,
                        rear: 0.0
                    }
                ),
                (
                    2,
                    Mix {
                        front: 0.9,
                        rear: 0.0
                    }
                ),
            ]
        );
        assert_eq!(
            routes.plan(0.0, 0.9).unwrap(),
            [(
                2,
                Mix {
                    front: 0.9,
                    rear: 0.0
                }
            )]
        );
        assert_eq!(
            Backend::Wasapi.routes(&nodes, Some(&nodes[2].id)).monitor,
            None
        );
        assert_eq!(
            Backend::Wasapi.routes(&nodes, Some(&nodes[3].id)).monitor,
            None
        );
    }

    #[test]
    fn absent_or_ambiguous_cable_does_not_send_mic_to_speakers() {
        let cable = "CABLE Input (VB-Audio Virtual Cable)";
        let nodes = [
            node("Speakers", Output),
            node("USB Cable Input", Output),
            node(cable, Input),
            node(cable, Output),
            node(cable, Output),
        ];
        for n in [3, 5] {
            let routes = Backend::Wasapi.routes(&nodes[..n], Some("Speakers"));
            assert_eq!(
                routes,
                Routes {
                    monitor: Some(0),
                    ..Routes::default()
                }
            );
            assert!(routes.plan(1.0, 1.0).is_err());
            assert!(routes.plan(1.0, 0.0).is_ok());
        }
    }

    #[test]
    fn rejects_nonfinite_and_out_of_range_gains() {
        let routes = Routes {
            monitor: Some(0),
            mic: Some(1),
            quad: false,
        };
        for bad in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            assert!(matches!(
                routes.plan(bad, 1.0),
                Err(PlatformError::InvalidArgument(_))
            ));
            assert!(matches!(
                routes.plan(1.0, bad),
                Err(PlatformError::InvalidArgument(_))
            ));
        }
        assert!(routes.plan(0.0, 0.0).unwrap().is_empty());
    }
}
