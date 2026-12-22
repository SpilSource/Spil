use std::sync::Arc;
use std::time::Duration;

use axum::{Extension, Router};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinSet, time::timeout};
use tokio_rustls::TlsAcceptor;

use super::{HubSecurity, SecurityError};

/// Created by the listener, never from a proxy header or JSON credential.
#[derive(Clone)]
pub(crate) struct TlsPeer {
    pub(crate) fingerprint: Option<String>,
    pub(super) exporter: [u8; 32],
}

impl HubSecurity {
    pub async fn serve(
        &self,
        listener: TcpListener,
        router: Router,
        shutdown: impl Future<Output = ()>,
    ) -> Result<(), SecurityError> {
        let config = self
            .identity
            .server_config()
            .map_err(|_| SecurityError::Identity)?;
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let slots = Arc::new(Semaphore::new(256));
        let mut tasks = JoinSet::new();
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                ()=&mut shutdown=>break,
                Some(_)=tasks.join_next(),if !tasks.is_empty()=>{},
                result=listener.accept()=>{
                    let (tcp,_)=result?;
                    let Ok(permit)=slots.clone().try_acquire_owned() else {continue};
                    let acceptor=acceptor.clone();
                    let router=router.clone();
                    tasks.spawn(async move {
                        let Ok(Ok(stream))=timeout(Duration::from_secs(8),acceptor.accept(tcp)).await else {return;};
                        let (_,tls)=stream.get_ref();
                        let fingerprint=tls.peer_certificates().and_then(|chain|chain.first()).map(|cert|spil_pki::fingerprint(cert.as_ref()));
                        let Ok(exporter)=tls.export_keying_material([0;32],b"EXPORTER-Spil-Pair-v1",None) else {return;};
                        let router=router.layer(Extension(TlsPeer{fingerprint,exporter})).layer(Extension(Arc::new(permit)));
                        let mut builder=Builder::new(TokioExecutor::new());
                        builder.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                        let _=builder.serve_connection_with_upgrades(TokioIo::new(stream),TowerToHyperService::new(router)).await;
                    });
                }
            }
        }
        tasks.shutdown().await;
        Ok(())
    }
}
