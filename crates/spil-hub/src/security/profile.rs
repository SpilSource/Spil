use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::prelude::{BASE64_STANDARD, Engine};
use qrcode::{QrCode, render::svg};
use uuid::Uuid;

use super::{HttpResult, HubSecurity, internal};
use crate::AppState;

impl HubSecurity {
    pub fn ca_fingerprint(&self) -> String {
        spil_pki::fingerprint(&self.identity.ca_der())
    }
}

pub(super) async fn qr(State(hub): State<AppState>, headers: HeaderMap) -> HttpResult<Response> {
    let s = hub.security()?;
    s.admin(&headers).await?;
    if s.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    let code = QrCode::new(format!("{}/api/ca.mobileconfig", s.origin)).map_err(internal)?;
    let svg = code.render::<svg::Color>().min_dimensions(320, 320).build();
    Ok(([(header::CONTENT_TYPE, "image/svg+xml")], svg).into_response())
}

pub(super) async fn download(State(hub): State<AppState>) -> HttpResult<Response> {
    let s = hub.security()?;
    if s.insecure {
        return Err(StatusCode::FORBIDDEN);
    }
    // Only the public root goes into the Apple profile. No enrollment secret
    // or admin-provided string is interpolated into the property list.
    let root = BASE64_STANDARD.encode(s.identity.ca_der());
    let profile = Uuid::new_v4();
    let cert = Uuid::new_v4();
    let fingerprint = s.ca_fingerprint();
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>PayloadType</key><string>Configuration</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadIdentifier</key><string>local.spil.{fingerprint}</string>
<key>PayloadUUID</key><string>{profile}</string>
<key>PayloadDisplayName</key><string>Spil Hub CA</string>
<key>PayloadContent</key><array><dict>
<key>PayloadType</key><string>com.apple.security.root</string>
<key>PayloadVersion</key><integer>1</integer>
<key>PayloadUUID</key><string>{cert}</string>
<key>PayloadIdentifier</key><string>local.spil.{fingerprint}.root</string>
<key>PayloadDisplayName</key><string>Spil Hub CA</string>
<key>PayloadContent</key><data>{root}</data>
</dict></array></dict></plist>"#
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-apple-aspen-config"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=spil-ca.mobileconfig",
            ),
        ],
        xml,
    )
        .into_response())
}
