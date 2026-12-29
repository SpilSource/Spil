mod access;
mod display;
mod grants;
pub(crate) use grants::Grants;
mod surface;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message as Frame, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response as HttpResponse};
use spil_protocol::jsonrpc::code;
use spil_protocol::methods::{
    self, ActionInvokeMethod, ActionLifecycleNotification, InputEventNotification,
    RenderDiffNotification, SessionHello, StateDeltaNotification, StateSnapshotMethod,
    SurfaceUpdate,
};
use spil_protocol::render::Activity;
use spil_protocol::{
    ActionPhase, ErrorObject, Message, Notification, PROTOCOL_VERSION, Request, Response, Role,
    RpcMethod, RpcNotification, Scope, Welcome, negotiate,
};
use tokio::time::{sleep, timeout};

use crate::AppState;
use crate::api::devices::DeviceInfo;
use crate::layout::Layout;
use crate::security::Lease;
use crate::state::{Event, Subscription};
use access::allowed;
use surface::Surface;

pub(crate) async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> HttpResponse {
    let lease = if let Some(s) = &state.security {
        match s.browser(&headers).await {
            Ok(lease) if lease.device.scopes.contains(&Scope::SurfacePress) => Some(lease),
            Ok(_) => return StatusCode::FORBIDDEN.into_response(),
            Err(error) => return error.into_response(),
        }
    } else {
        if !origin_allowed(&headers) || (state.pc.is_some() && !local_host(&headers)) {
            return StatusCode::FORBIDDEN.into_response();
        }
        None
    };
    upgrade
        .max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| serve(socket, state, lease, None))
}

pub(crate) async fn external(
    State(hub): State<AppState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> HttpResponse {
    let Ok(security) = hub.security() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if security.insecure
        || headers.contains_key(header::COOKIE)
        || headers.contains_key(header::ORIGIN)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(code) = security.limit("surface.hello", 120).await {
        return code.into_response();
    }
    upgrade
        .max_frame_size(64 * 1024)
        .max_message_size(64 * 1024)
        .on_upgrade(move |mut socket| async move {
            let Ok(Some(Ok(Frame::Text(text)))) =
                timeout(Duration::from_secs(8), socket.recv()).await
            else {
                return;
            };
            let Ok(Message::Request(request)) = serde_json::from_str(&text) else {
                return;
            };
            if request.method != SessionHello::NAME {
                return;
            }
            let Ok(hello) = methods::request_params::<SessionHello>(&request) else {
                return;
            };
            let Some(spil_protocol::Credential::Bearer { token }) = hello.credential else {
                return;
            };
            let Ok(security) = hub.security() else { return };
            let Ok(lease) = security.surface(token.expose()).await else {
                return;
            };
            serve(socket, hub, Some(lease), Some(request)).await;
        })
}

// A Host controlled by another origin (e.g. after a DNS change) must not
// acquire loopback PC controls just because that origin matches itself.
pub(crate) fn local_host(headers: &HeaderMap) -> bool {
    headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .and_then(|host| host.parse::<axum::http::uri::Authority>().ok())
        .is_some_and(|authority| {
            let host = authority.host();
            host.eq_ignore_ascii_case("localhost")
                || host == "[::1]"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|addr| addr.is_loopback())
        })
}

fn origin_allowed(headers: &HeaderMap) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        // Only used on the loopback preview, including native test clients.
        return true;
    };
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    origins.next().is_none()
        && origin.to_str().is_ok_and(|origin| {
            origin
                .strip_prefix("http://")
                .or_else(|| origin.strip_prefix("https://"))
                .is_some_and(|authority| authority.eq_ignore_ascii_case(host))
        })
}

async fn serve(
    mut socket: WebSocket,
    hub: AppState,
    mut lease: Option<Lease>,
    first: Option<Request>,
) {
    let mut client = Session {
        grant: None,
        external: first.is_some(),
        device: lease.as_ref().map(|l| l.device.clone()),
        connected: std::time::Instant::now(),
        hub,
        surface: None,
        subscription: None,
        layout: None,
    };
    let mut welcome = match first {
        Some(request) => match client.hello(request).await {
            Ok(messages) => Some(messages),
            Err(_) => return,
        },
        None => None,
    };
    let deadline = sleep(Duration::from_secs(10));
    let invalidated = async {
        match &mut lease {
            Some(lease) => lease.invalidated().await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(deadline, invalidated);
    loop {
        let output = tokio::select! {
            biased;
            ()=&mut invalidated=>break,
            _=std::future::ready(()), if welcome.is_some()=>Ok(welcome.take().unwrap_or_default()),
            _ = &mut deadline, if client.subscription.is_none() => break,
            change = Layout::wait(&mut client.layout) => {
                let Some(change)=change else {break};
                client.changed(change).await
            }
            event = next_event(&mut client.subscription) => {
                // Lagged surfaces reconnect for a consistent snapshot instead of
                // applying an incomplete run of action and render notifications.
                let Some(event) = event else { break };
                client.reflect(event).await
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Frame::Text(text))) => client.receive(text.as_str()).await,
                Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                _ => break,
            },
        };
        let Ok(messages) = output else { break };
        for message in messages {
            let Ok(text) = serde_json::to_string(&message) else {
                return;
            };
            if !matches!(
                timeout(
                    Duration::from_secs(5),
                    socket.send(Frame::Text(text.into()))
                )
                .await,
                Ok(Ok(()))
            ) {
                return;
            }
        }
    }
}

async fn next_event(subscription: &mut Option<Subscription>) -> Option<Arc<Event>> {
    match subscription {
        Some(sub) => sub.events.recv().await.ok(),
        None => std::future::pending().await,
    }
}

struct Session {
    grant: Option<Arc<grants::FrameAssets>>,
    external: bool,
    hub: AppState,
    device: Option<DeviceInfo>,
    connected: std::time::Instant,
    surface: Option<Surface>,
    subscription: Option<Subscription>,
    layout: Option<Layout>,
}

type Output = Result<Vec<Message>, ErrorObject>;

impl Session {
    async fn receive(&mut self, text: &str) -> Output {
        let message = match serde_json::from_str::<Message>(text) {
            Ok(message) => message,
            Err(error) => {
                let error = if error.is_syntax() || error.is_eof() {
                    ErrorObject::parse_error("malformed JSON")
                } else {
                    ErrorObject::invalid_request("invalid JSON-RPC envelope")
                };
                return Ok(vec![Message::Response(Response::failure(None, error))]);
            }
        };
        match message {
            Message::Request(request) => {
                let id = request.id.clone();
                self.request(request).await.or_else(|error| {
                    Ok(vec![Message::Response(Response::failure(Some(id), error))])
                })
            }
            Message::Notification(notification) => self.notify(notification).await,
            Message::Response(_) => Ok(Vec::new()),
        }
    }

    async fn request(&mut self, request: Request) -> Output {
        if request.method == SessionHello::NAME {
            return self.hello(request).await;
        }
        let Some(surface) = self.surface.as_mut() else {
            return Err(ErrorObject::new(
                code::HANDSHAKE_REQUIRED,
                "send session.hello first",
            ));
        };
        match request.method.as_str() {
            StateSnapshotMethod::NAME => {
                let params = methods::request_params::<StateSnapshotMethod>(&request)?;
                if surface.configured() {
                    if params.stream.as_str() != "layout" {
                        return Err(ErrorObject::invalid_params("unknown stream"));
                    }
                    let sub = self.hub.subscribe().await.ok_or_else(hub_unavailable)?;
                    if self.layout.is_none() {
                        self.layout = Some(
                            Layout::new(
                                &self.hub,
                                self.device.as_ref().ok_or_else(hub_unavailable)?.clone(),
                            )
                            .ok_or_else(hub_unavailable)?,
                        );
                    }
                    self.subscription = Some(sub);
                    let snapshot = spil_protocol::StateSnapshot {
                        stream: params.stream,
                        seq: 0,
                        entries: Default::default(),
                    };
                    let response = methods::respond::<StateSnapshotMethod>(request.id, &snapshot)
                        .map_err(encoding)?;
                    let mut messages = vec![Message::Response(response)];
                    messages.extend(self.changed(crate::layout::Change::Reset).await?);
                    return Ok(messages);
                }
                let sub = match (surface.pc(), params.stream.as_str()) {
                    (true, "pc") => {
                        self.hub
                            .pc
                            .as_ref()
                            .ok_or_else(hub_unavailable)?
                            .subscribe()
                            .await
                    }
                    (false, "mock") => self.hub.subscribe().await.ok_or_else(hub_unavailable)?,
                    _ => return Err(ErrorObject::invalid_params("unknown stream")),
                };
                let mut visible = (*sub.snapshot).clone();
                if let Some(device) = &self.device {
                    visible
                        .entries
                        .retain(|key, _| device.visible(surface.pc(), key));
                }
                let response = methods::respond::<StateSnapshotMethod>(request.id, &visible)
                    .map_err(encoding)?;
                surface.reset();
                self.subscription = Some(sub);
                let mut messages = vec![Message::Response(response)];
                self.render(None, &mut messages)?;
                Ok(messages)
            }
            ActionInvokeMethod::NAME => Err(ErrorObject::new(
                code::FORBIDDEN,
                "only deck input is permitted",
            )),
            _ => Err(ErrorObject::method_not_found(&request.method)),
        }
    }

    async fn hello(&mut self, request: Request) -> Output {
        if self.surface.is_some() {
            return Err(ErrorObject::invalid_request("session already established"));
        }
        let hello = methods::request_params::<SessionHello>(&request)
            .map_err(|_| ErrorObject::invalid_params("invalid hello"))?;
        if hello.role != Role::Surface || hello.credential.is_some() != self.external {
            return Err(ErrorObject::new(
                code::FORBIDDEN,
                "expected a surface session",
            ));
        }
        let negotiated_version = negotiate(PROTOCOL_VERSION, hello.protocol_version)
            .map_err(|error| ErrorObject::unsupported_protocol_version(error.to_string()))?;
        let [layout] = hello
            .capabilities
            .surfaces
            .try_into()
            .map_err(|_| ErrorObject::invalid_params("declare one surface"))?;
        if self.external && hello.kind != layout.kind {
            return Err(ErrorObject::invalid_params("kind does not match manifest"));
        }
        let surface = Surface::new(layout, self.external || hello.kind == "simulator")?;
        if surface.configured() && (self.device.is_none() || self.hub.config.is_none()) {
            return Err(ErrorObject::new(
                code::FORBIDDEN,
                "configured deck is disabled",
            ));
        }
        if surface.pc() && self.hub.pc.is_none() {
            return Err(ErrorObject::new(code::FORBIDDEN, "PC deck is disabled"));
        }
        let (node_id, scopes) = if let Some(device) = &self.device {
            let profile = if surface.pc() { "pc" } else { "studio" };
            if !surface.configured()
                && !device.profiles.is_empty()
                && !device.profiles.iter().any(|id| id == profile)
            {
                return Err(ErrorObject::new(code::FORBIDDEN, "profile unavailable"));
            }
            self.hub
                .security()
                .map_err(|_| hub_unavailable())?
                .seen(&device.id, &hello.node_version, self.connected.elapsed())
                .await
                .map_err(|_| hub_unavailable())?;
            (device.id.clone(), device.scopes.clone())
        } else {
            let node = getrandom::u64().map_err(|_| hub_unavailable())?;
            (format!("web-{node:016x}"), vec![Scope::SurfacePress])
        };
        let welcome = Welcome {
            negotiated_version,
            node_id: node_id.into(),
            scopes,
            hub_id: self.hub.hub_id.to_string(),
            hub_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let response = methods::respond::<SessionHello>(request.id, &welcome).map_err(encoding)?;
        self.surface = Some(surface);
        Ok(vec![Message::Response(response)])
    }

    async fn notify(&mut self, notification: Notification) -> Output {
        let mut messages = Vec::new();
        let (Some(surface), Some(sub)) = (&mut self.surface, &self.subscription) else {
            return Ok(messages);
        };
        if let Some(layout) = &mut self.layout {
            match notification.method.as_str() {
                InputEventNotification::NAME => {
                    if let Ok(input) =
                        methods::notification_params::<InputEventNotification>(&notification)
                        && let Some((index, gesture)) = surface.input(input)
                    {
                        if let Some(change) =
                            layout.paginate(index, gesture == surface::Gesture::Hold)
                        {
                            return self.changed(change).await;
                        }
                        layout.press(&self.hub, index).await;
                    }
                }
                methods::LayoutSelection::NAME => {
                    if let Ok(selection) =
                        methods::notification_params::<methods::LayoutSelection>(&notification)
                    {
                        return self.changed(crate::layout::Change::Select(selection)).await;
                    }
                }
                SurfaceUpdate::NAME => {
                    if let Ok(next) = methods::notification_params::<SurfaceUpdate>(&notification)
                        && surface.update(next)
                    {
                        return self.changed(crate::layout::Change::Reset).await;
                    }
                }
                _ => {}
            }
            return Ok(messages);
        }
        match notification.method.as_str() {
            InputEventNotification::NAME => {
                if let Ok(input) =
                    methods::notification_params::<InputEventNotification>(&notification)
                    && let Some((index, _)) = surface.input(input)
                    && allowed(self.device.as_ref(), surface.pc(), index)
                {
                    if surface.pc() {
                        let pc = self.hub.pc.as_ref().ok_or_else(hub_unavailable)?;
                        pc.press(index, &sub.snapshot).await?;
                    } else if !self.hub.press(index).await {
                        return Err(hub_unavailable());
                    }
                }
            }
            SurfaceUpdate::NAME => {
                if let Ok(layout) = methods::notification_params::<SurfaceUpdate>(&notification)
                    && surface.update(layout)
                {
                    self.render(None, &mut messages)?;
                }
            }
            _ => {}
        }
        Ok(messages)
    }

    async fn changed(&mut self, change: crate::layout::Change) -> Output {
        let layout = self.layout.as_mut().ok_or_else(hub_unavailable)?;
        let surface = self.surface.as_mut().ok_or_else(hub_unavailable)?;
        let sub = self.subscription.as_ref().ok_or_else(hub_unavailable)?;
        let update = layout
            .refresh(&self.hub, &sub.snapshot, change, surface.manifest())
            .await;
        if update.reset {
            surface.reset();
        } else if update.cancel {
            surface.cancel_presses();
        }
        let mut messages = Vec::new();
        if let Some(info) = update.info {
            messages.push(notify::<methods::LayoutChanged>(&info)?);
        }
        if let Some(diff) = surface
            .configured_diff(&self.hub, layout, &sub.snapshot)
            .await?
        {
            if surface.manifest().is_some() {
                let device = self.device.as_ref().ok_or_else(hub_unavailable)?;
                let editor = self.hub.editor().map_err(|_| hub_unavailable())?;
                self.grant = editor
                    .grants
                    .publish(device, layout.revision(), surface.contents());
            }
            messages.push(notify::<RenderDiffNotification>(&diff)?);
        }
        Ok(messages)
    }

    async fn reflect(&mut self, event: Arc<Event>) -> Output {
        if self.layout.is_some() {
            if event.delta.is_none() {
                return Ok(vec![]);
            }
            if let Some(sub) = &mut self.subscription {
                sub.snapshot = event.snapshot.clone();
            }
            return self.changed(crate::layout::Change::State).await;
        }
        let mut messages = Vec::new();
        let pc = self.surface.as_ref().is_some_and(Surface::pc);
        let activity = if let Some((index, lifecycle)) = &event.action
            && allowed(self.device.as_ref(), pc, *index)
        {
            messages.push(notify::<ActionLifecycleNotification>(lifecycle)?);
            let status = match lifecycle.phase {
                ActionPhase::Accepted | ActionPhase::Running => Activity::Pending,
                ActionPhase::Done => Activity::Done,
                ActionPhase::Failed { .. } => Activity::Failed,
            };
            Some((*index, status))
        } else {
            None
        };
        if let Some(delta) = &event.delta {
            if delta.stream.as_str() == "pc"
                && let Some(surface) = self.surface.as_mut()
            {
                // A gesture belongs to the machine and focused app seen on down.
                surface.cancel_presses();
            }
            let mut delta = delta.clone();
            if let Some(device) = &self.device {
                delta.changes.retain(|key, _| device.visible(pc, key));
            }
            messages.push(notify::<StateDeltaNotification>(&delta)?);
        }
        if let Some(sub) = &mut self.subscription {
            sub.snapshot = Arc::clone(&event.snapshot);
        }
        self.render(activity, &mut messages)?;
        Ok(messages)
    }

    fn render(
        &mut self,
        action: Option<(usize, Activity)>,
        messages: &mut Vec<Message>,
    ) -> Result<(), ErrorObject> {
        if let (Some(surface), Some(sub)) = (&mut self.surface, &self.subscription) {
            let pc = if surface.pc() {
                self.hub.pc.as_ref()
            } else {
                None
            };
            let render = |i, state: &_, activity| match pc {
                _ if !allowed(self.device.as_ref(), pc.is_some(), i) => {
                    spil_protocol::ControlContent::Clear
                }
                Some(pc) => pc.bindings.render(i, state, activity),
                None => self.hub.deck.render(i, state, activity),
            };
            if let Some(diff) = surface.render(render, &sub.snapshot, action)? {
                messages.push(notify::<RenderDiffNotification>(&diff)?);
            }
        }
        Ok(())
    }
}

fn notify<N: RpcNotification>(params: &N::Params) -> Result<Message, ErrorObject> {
    methods::notification::<N>(params)
        .map(Message::Notification)
        .map_err(encoding)
}

fn encoding(_: serde_json::Error) -> ErrorObject {
    ErrorObject::internal("could not encode reply")
}

fn hub_unavailable() -> ErrorObject {
    ErrorObject::internal("hub unavailable")
}
