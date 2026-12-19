//! Discovery never launches a server. A single foreground consent command
//! owns the service for the lifetime of this engine, across window closes.
use crate::Context;
use axiom_engine::provider::{DiscoveryError, Readiness};
use axiom_infrastructure::Git;
use axiom_providers::T3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diagnostics {
    pub git: Option<String>,
    pub service: Service,
    pub worker_slots: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Service {
    Unsupported,
    NeedProfile,
    Unavailable,
    CanStart,
    Starting,
    Owned,
}

#[derive(Default)]
pub(crate) struct Supervisor {
    #[cfg(target_os = "linux")]
    child: tokio::sync::Mutex<Option<axiom_providers::WorkerService>>,
}

impl Supervisor {
    fn state(&self, offline: bool) -> Service {
        if !cfg!(target_os = "linux") {
            return Service::Unsupported;
        }
        #[cfg(target_os = "linux")]
        {
            let Ok(mut child) = self.child.try_lock() else {
                return Service::Starting;
            };
            if child.as_mut().is_some_and(|c| c.running()) {
                return Service::Owned;
            }
        }
        if !std::env::var_os("T3CODE_HOME").is_some_and(|v| std::path::Path::new(&v).is_absolute())
        {
            return Service::NeedProfile;
        }
        if offline {
            Service::CanStart
        } else {
            Service::Unavailable
        }
    }

    pub(crate) async fn stop(&self) {
        #[cfg(target_os = "linux")]
        if let Some(child) = self.child.lock().await.take() {
            child.stop().await;
        }
    }
}

impl Context {
    pub(crate) async fn discover(&self) -> crate::workflows::Reply {
        let (git, result) = tokio::join!(Git::version(&self.profile), T3.local());
        let worker_slots = match &result {
            Ok((_, Some(cli))) => cli.worker().pool().await.ok().map(|pool| pool.capacity),
            _ => None,
        };
        let service = self.supervisor().state(matches!(&result,
            Ok((report, _)) if report.version == "0.1.16" && report.server == Readiness::NotReady));
        crate::workflows::Reply::Discovery(
            result.map(|(discovery, cli)| (discovery, cli.is_some())),
            Diagnostics {
                git,
                service,
                worker_slots,
            },
        )
    }

    #[cfg(not(target_os = "linux"))]
    pub(crate) async fn start_service(&self) -> Result<(), DiscoveryError> {
        Err(DiscoveryError::Denied)
    }

    #[cfg(target_os = "linux")]
    pub(crate) async fn start_service(&self) -> Result<(), DiscoveryError> {
        if self.supervisor().state(true) != Service::CanStart || self.stopping() {
            return Err(DiscoveryError::Denied);
        }
        let mut child = self
            .supervisor()
            .child
            .try_lock()
            .map_err(|_| DiscoveryError::Denied)?;
        if child.as_mut().is_some_and(|c| c.running()) {
            return Err(DiscoveryError::Denied);
        }
        *child = Some(axiom_providers::WorkerService::start(&self.profile).await?);
        Ok(())
    }
}
