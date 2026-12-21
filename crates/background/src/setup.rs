//! Discovery never launches a server. Operations are scoped to a single
//! discovery revision. A stale window cannot stop a later service.
mod catalog;
pub use catalog::AdvertisedModels;
mod profile;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use crate::Context;
use axiom_engine::ids::RequestId;
use axiom_engine::provider::DiscoveryError;
use axiom_infrastructure::Git;
use axiom_providers::T3;
pub use axiom_providers::{ServiceFailure, WorkerPaths, WorkerTools};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

pub const WORKER_CLI: &str = T3::VERSION;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diagnostics {
    pub git: Option<String>,
    pub service: Service,
    pub worker_slots: Option<u16>,
    pub revision: RequestId,
    pub configuration: Box<Configuration>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configuration {
    pub paths: WorkerPaths,
    pub overrides: WorkerPaths,
    pub saved: bool,
    pub problem: Option<ServiceFailure>,
    pub tools: WorkerTools,
    pub advertised: Option<AdvertisedModels>,
}

impl Configuration {
    fn needs_profile(&self) -> bool {
        !self.saved && (!cfg!(target_os = "linux") || self.overrides.home.as_os_str().is_empty())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Action {
    Save(WorkerPaths),
    Start,
    Stop,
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
struct Session {
    revision: RequestId,
    child: Option<axiom_providers::WorkerService>,
}

#[derive(Default)]
pub(crate) struct Supervisor {
    session: Mutex<Session>,
    pub(crate) access: tokio::sync::RwLock<()>,
}

impl Supervisor {
    pub(crate) async fn init(profile: &std::path::Path) -> Result<Self, crate::Error> {
        {
            let profile = profile.to_owned();
            let saved = tokio::task::spawn_blocking(move || profile::load(&profile))
                .await
                .map_err(|_| crate::Error::Storage)?
                .map_err(|_| DiscoveryError::Denied)
                .transpose();
            WorkerPaths::bind(saved).map_err(|_| crate::Error::Storage)?;
        }
        Ok(Self::default())
    }

    pub(crate) async fn stop(&self) -> Result<(), ServiceFailure> {
        if let Some(child) = self.session.lock().await.child.take() {
            stop_child(child).await?;
        }
        Ok(())
    }

    fn snapshot(&self) -> (RequestId, Option<Service>) {
        let Ok(mut session) = self.session.try_lock() else {
            // A transient revision is never accepted for a mutation.
            return (RequestId::new(), Some(Service::Starting));
        };
        if session.child.as_mut().is_some_and(|c| c.running()) {
            return (session.revision, Some(Service::Owned));
        }
        (session.revision, None)
    }
}

impl Context {
    async fn configuration(&self) -> Configuration {
        let profile = self.profile.clone();
        let inspect = tokio::task::spawn_blocking(move || {
            let mut config = Configuration {
                overrides: WorkerPaths::overrides(),
                saved: WorkerPaths::saved().is_ok_and(|v| v.is_some()),
                advertised: catalog::available(),
                ..Default::default()
            };
            match WorkerPaths::effective() {
                Ok(paths) => {
                    config.paths = paths;
                    if config.paths.home.as_os_str().is_empty() {
                        config.paths.home = profile::proposed(&profile);
                    } else {
                        config.problem = profile::check(&profile, &config.paths.home, false).err();
                    }
                }
                Err(DiscoveryError::InvalidPath) => {
                    config.problem = Some(ServiceFailure::InvalidHome)
                }
                Err(_) => config.problem = Some(ServiceFailure::Configuration),
            }
            config
        });
        let (config, tools) = tokio::join!(inspect, WorkerTools::inspect());
        let mut config = config.unwrap_or_else(|_| Configuration {
            problem: Some(ServiceFailure::Configuration),
            ..Default::default()
        });
        config.tools = tools;
        #[cfg(not(target_os = "linux"))]
        if !config.overrides.codex.as_os_str().is_empty() {
            config.problem.get_or_insert(ServiceFailure::Configuration);
        }
        #[cfg(not(target_os = "linux"))]
        if config.tools.system_policy {
            config.tools.system_policy = tokio::task::spawn_blocking(|| {
                trusted_policy(std::path::Path::new(axiom_providers::REQUIREMENTS))
            })
            .await
            .unwrap_or(false);
        }
        config
    }

    pub(crate) async fn discover(&self) -> crate::workflows::Reply {
        let (revision, owned) = self.supervisor().snapshot();
        let (git, result, configuration) = tokio::join!(
            Git::version(&self.profile),
            T3.local(),
            self.configuration()
        );
        let worker_slots = match &result {
            Ok((_, Some(cli))) => cli.worker().pool().await.ok().map(|pool| pool.capacity),
            _ => None,
        };
        let service = owned.unwrap_or_else(|| {
            if configuration.needs_profile() {
                Service::NeedProfile
            } else if configuration.problem.is_none()
                && configuration.tools.problem().is_none()
                && matches!(&result, Ok((report, _)) if T3::can_start_service(report))
            {
                Service::CanStart
            } else {
                Service::Unavailable
            }
        });
        crate::workflows::Reply::Discovery(
            result.map(|(discovery, cli)| (discovery, cli.is_some())),
            Diagnostics {
                git,
                service,
                worker_slots,
                revision,
                configuration: Box::new(configuration),
            },
        )
    }

    pub(crate) async fn service(
        &self,
        revision: RequestId,
        action: Action,
    ) -> Result<(), ServiceFailure> {
        use ServiceFailure::*;
        let mut session = self.supervisor().session.try_lock().map_err(|_| Busy)?;
        if session.revision != revision {
            return Err(Stale);
        }
        if self.stopping() || self.working() || self.other_activity() {
            return Err(Busy);
        }
        // An idle executor can still have a reserved turn with a lost reply.
        // Leave the original service available for inspection in that case.
        if !matches!(action, Action::Start)
            && self
                .db
                .pending_recovery()
                .await
                .map_err(|_| Busy)?
                .iter()
                .any(|work| {
                    use axiom_infrastructure::recovery::Pending;
                    match work {
                        Pending::Publication(_) | Pending::Draft(_) => false,
                        // A completed candidate stays visible to Git revalidation
                        // after the provider lease has already been released.
                        Pending::Implementation(run) => !run.permits_replacement(),
                        // The scheduler projects only active leases here.
                        Pending::Worker(_)
                        | Pending::Planning(_)
                        | Pending::Review(_)
                        | Pending::Clarification(_) => true,
                    }
                })
        {
            return Err(ServiceFailure::Pending);
        }
        session.revision = RequestId::new();
        let owned = session.child.as_mut().is_some_and(|c| c.running());
        match action {
            Action::Stop if owned => {
                let child = session.child.take().ok_or(Stale)?;
                stop_child(child).await?;
            }
            Action::Stop => return Err(Stale),
            _ if owned => return Err(Busy),
            Action::Save(paths) => {
                let profile = self.profile.clone();
                let catalog = self.db.catalog().await.map_err(|_| Configuration)?;
                let paths = tokio::task::spawn_blocking(move || {
                    profile::outside_checkouts(&catalog, &paths.home)?;
                    profile::save(&profile, paths)
                })
                .await
                .map_err(|_| Configuration)??;
                WorkerPaths::bind(Some(Ok(paths)))?;
            }
            Action::Start => {
                let config = self.configuration().await;
                if config.needs_profile() {
                    return Err(InvalidHome);
                }
                if let Some(error) = config.problem.or_else(|| config.tools.problem()) {
                    return Err(error);
                }
                let catalog = self.db.catalog().await.map_err(|_| Configuration)?;
                tokio::task::spawn_blocking(move || {
                    profile::outside_checkouts(&catalog, &config.paths.home)
                })
                .await
                .map_err(|_| Configuration)??;
                if self.paused().await || self.stopping() {
                    return Err(Busy);
                }
                // Drop an exited service and its exclusive home lock before a new explicit start.
                session.child.take();
                #[cfg(target_os = "linux")]
                let child = axiom_providers::WorkerService::start(&self.profile).await?;
                #[cfg(not(target_os = "linux"))]
                let child =
                    axiom_providers::WorkerService::start(&self.profile, trusted_worker).await?;
                session.child = Some(child);
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
use windows::trusted_policy;
#[cfg(target_os = "macos")]
fn trusted_policy(path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    path.parent().is_some_and(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0)
    }) && path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.uid() == 0 && m.mode() & 0o022 == 0 && m.nlink() == 1)
}

#[cfg(not(target_os = "linux"))]
fn trusted_worker(directory: &std::path::Path, home: &std::path::Path) -> bool {
    trusted_policy(std::path::Path::new(axiom_providers::REQUIREMENTS))
        && profile::check(directory, home, false).is_ok()
}

async fn stop_child(child: axiom_providers::WorkerService) -> Result<(), ServiceFailure> {
    #[cfg(target_os = "linux")]
    {
        child.stop().await;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    child.stop().await
}
