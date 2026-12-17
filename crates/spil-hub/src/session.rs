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
use crate::state::{Event, Subscription};
use surface::Surface;

pub(crate) async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> HttpResponse {
    if !origin_allowed(&headers) || (state.pc.is_some() && !local_host(&headers)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade
        .max_message_size(64 * 1024)
        .max_frame_size(64 * 1024)
        .on_upgrade(move |socket| serve(socket, state))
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
        // Native clients do not send Origin. Browser credentials arrive with M3.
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

async fn serve(mut socket: WebSocket, hub: AppState) {
    let mut client = Session {
        hub,
        surface: None,
        subscription: None,
    };
    let deadline = sleep(Duration::from_secs(10));
    tokio::pin!(deadline);
    loop {
        let output = tokio::select! {
            _ = &mut deadline, if client.subscription.is_none() => break,
            incoming = socket.recv() => match incoming {
                Some(Ok(Frame::Text(text))) => client.receive(text.as_str()).await,
                Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                _ => break,
            },
            event = next_event(&mut client.subscription) => {
                // Lagged surfaces reconnect for a consistent snapshot instead of
                // applying an incomplete run of action and render notifications.
                let Some(event) = event else { break };
                client.reflect(event)
            }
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
    hub: AppState,
    surface: Option<Surface>,
    subscription: Option<Subscription>,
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
            return self.hello(request);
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
                let response = methods::respond::<StateSnapshotMethod>(request.id, &sub.snapshot)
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

    fn hello(&mut self, request: Request) -> Output {
        if self.surface.is_some() {
            return Err(ErrorObject::invalid_request("session already established"));
        }
        let hello = methods::request_params::<SessionHello>(&request)
            .map_err(|_| ErrorObject::invalid_params("invalid hello"))?;
        if hello.role != Role::Surface || hello.credential.is_some() {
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
        let surface = Surface::new(layout)?;
        if surface.pc() && self.hub.pc.is_none() {
            return Err(ErrorObject::new(code::FORBIDDEN, "PC deck is disabled"));
        }
        let node = getrandom::u64().map_err(|_| hub_unavailable())?;
        let welcome = Welcome {
            negotiated_version,
            node_id: format!("web-{node:016x}").into(),
            scopes: vec![Scope::SurfacePress],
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
        match notification.method.as_str() {
            InputEventNotification::NAME => {
                if let Ok(input) =
                    methods::notification_params::<InputEventNotification>(&notification)
                    && let Some(index) = surface.input(input)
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

    fn reflect(&mut self, event: Arc<Event>) -> Output {
        let mut messages = Vec::new();
        let activity = if let Some((index, lifecycle)) = &event.action {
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
            messages.push(notify::<StateDeltaNotification>(delta)?);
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
