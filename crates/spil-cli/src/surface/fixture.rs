use std::collections::VecDeque;

use anyhow::{Context, Result, bail, ensure};
use spil_protocol::{
    AssetHash, ControlContent, ControlRender, Credential, DisplayTier, InputKind, Message,
    PROTOCOL_VERSION, RenderDiff, RichButton, Role, RpcMethod, RpcNotification, Scope,
    SecretString, StateSnapshot, SurfaceDecl, Welcome,
    methods::{
        self, InputEventNotification, LayoutChanged, LayoutInfo, RenderDiffNotification,
        SessionHello, StateSnapshotMethod,
    },
    negotiate,
    render::{Activity, Tone},
};

use super::{
    session::{self, Peer},
    unknown,
};

struct Fixture<'a> {
    pad: &'a SurfaceDecl,
    frames: VecDeque<String>,
    seq: u64,
}

pub(super) async fn check(pad: &SurfaceDecl) -> Result<()> {
    let mut peer = Fixture {
        pad,
        frames: VecDeque::new(),
        seq: 0,
    };
    let token = SecretString::new("offline");
    let mut screen = session::start(&mut peer, pad, token.clone()).await?;
    let id = pad.controls[0].id.clone();
    let content = sample(pad.display);
    let mut expected = screen.content.clone();
    expected.insert(id.clone(), content.clone());
    peer.render(vec![
        ControlRender {
            control: id,
            content,
        },
        ControlRender {
            control: unknown(pad),
            content: ControlContent::Clear,
        },
    ])?;
    screen.delta(pad, peer.notice::<RenderDiffNotification>().await?)?;
    ensure!(
        screen.content == expected,
        "diff changed unrelated controls or admitted an unknown id"
    );

    peer.seq += 1; // Lose one render in transit.
    peer.render(vec![ControlRender {
        control: pad.controls[0].id.clone(),
        content: ControlContent::Clear,
    }])?;
    let gap = peer.notice::<RenderDiffNotification>().await?;
    ensure!(
        screen.delta(pad, gap).is_err() && screen.content == expected,
        "applied a render across a gap"
    );
    session::probe(&mut peer, pad, &mut screen).await?;
    ensure!(
        screen.content.values().all(|c| *c == ControlContent::Clear),
        "resync retained stale content"
    );
    let mut reconnect = Fixture {
        pad,
        frames: VecDeque::new(),
        seq: 0,
    };
    session::start(&mut reconnect, pad, token)
        .await
        .context("offline reconnect")?;
    Ok(())
}

fn sample(display: DisplayTier) -> ControlContent {
    match display {
        DisplayTier::None => ControlContent::Clear,
        DisplayTier::Led => ControlContent::Led { on: true },
        DisplayTier::RgbLed => ControlContent::RgbLed { rgb: [10, 20, 30] },
        DisplayTier::Bitmap { .. } => ControlContent::Bitmap {
            asset: AssetHash::from_digest([1; 32]),
        },
        DisplayTier::Rich => ControlContent::Rich(RichButton {
            label: "Test".into(),
            icon: None,
            tone: Tone::Accent,
            active: true,
            available: true,
            activity: Activity::Idle,
        }),
    }
}

impl Fixture<'_> {
    fn render(&mut self, controls: Vec<ControlRender>) -> Result<()> {
        self.seq += 1;
        let diff = RenderDiff {
            surface: self.pad.id.clone(),
            seq: self.seq,
            controls,
        };
        let note = methods::notification::<RenderDiffNotification>(&diff)?;
        self.frames.push_back(serde_json::to_string(&note)?);
        Ok(())
    }
}

impl Peer for Fixture<'_> {
    async fn read(&mut self) -> Result<String> {
        self.frames.pop_front().context("missing fixture reply")
    }

    async fn write(&mut self, text: String) -> Result<()> {
        match serde_json::from_str::<Message>(&text)? {
            Message::Request(req) if req.method == SessionHello::NAME => {
                let hello = methods::request_params::<SessionHello>(&req)?;
                ensure!(
                    hello.role == Role::Surface
                        && hello.kind == self.pad.kind
                        && hello.capabilities.surfaces.as_slice() == std::slice::from_ref(self.pad)
                        && matches!(hello.credential, Some(Credential::Bearer { .. })),
                    "invalid surface hello"
                );
                let welcome = Welcome {
                    negotiated_version: negotiate(PROTOCOL_VERSION, hello.protocol_version)?,
                    node_id: "fixture".into(),
                    scopes: vec![Scope::SurfacePress],
                    hub_id: "offline".into(),
                    hub_version: env!("CARGO_PKG_VERSION").into(),
                };
                let reply = methods::respond::<SessionHello>(req.id, &welcome)?;
                self.frames.push_back(serde_json::to_string(&reply)?);
            }
            Message::Request(req) if req.method == StateSnapshotMethod::NAME => {
                let params = methods::request_params::<StateSnapshotMethod>(&req)?;
                ensure!(params.stream.as_str() == "layout", "expected layout stream");
                let state = StateSnapshot {
                    stream: params.stream,
                    seq: 0,
                    entries: Default::default(),
                };
                let reply = methods::respond::<StateSnapshotMethod>(req.id, &state)?;
                self.frames.push_back(serde_json::to_string(&reply)?);
                let layout = LayoutInfo {
                    cols: self.pad.grid.cols,
                    rows: self.pad.grid.rows,
                    ..Default::default()
                };
                let note = methods::notification::<LayoutChanged>(&layout)?;
                self.frames.push_back(serde_json::to_string(&note)?);
                self.render(
                    self.pad
                        .controls
                        .iter()
                        .map(|key| ControlRender {
                            control: key.id.clone(),
                            content: ControlContent::Clear,
                        })
                        .collect(),
                )?;
            }
            Message::Notification(note) if note.method == InputEventNotification::NAME => {
                let input = methods::notification_params::<InputEventNotification>(&note)?;
                ensure!(
                    input.surface == self.pad.id
                        && input.event == InputKind::Up
                        && !self.pad.controls.iter().any(|key| key.id == input.control),
                    "unsafe probe input"
                );
            }
            _ => bail!("unexpected message to surface fixture"),
        }
        Ok(())
    }
}
