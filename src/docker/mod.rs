//! Docker for sandboxes, through a proxy that keeps containers inside the sandbox's folders.
//!
//! A workspace that has Docker turned on gets a socket of its own, which its sandbox sees as
//! `/run/rustyshell-docker/docker.sock`. Behind it, outside the sandbox, every request is
//! checked against [`rules`] and passed on to the user's daemon, or refused with a message the
//! `docker` command shows. The proxy runs while the workspace has Docker on and terminals open:
//! its first terminal starts it, and its last one stops it.

#[cfg(unix)]
pub mod http;
#[cfg(unix)]
mod proxy;
#[cfg(unix)]
pub mod rules;
#[cfg(all(test, unix))]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a sandbox's proxy lets through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub workspace: u64,
    /// The folders containers may mount, with their links resolved: the project and the
    /// workspace's writable folders.
    pub roots: Vec<PathBuf>,
}

/// Where a sandbox sees its proxy's folder, and the socket in it.
pub const SANDBOX_FOLDER: &str = "/run/rustyshell-docker";
pub const SOCKET: &str = "docker.sock";

#[cfg(unix)]
struct Running {
    scope: Scope,
    _proxy: proxy::Proxy,
}

/// The proxies of the workspaces that have Docker on.
pub struct Proxies {
    #[cfg_attr(not(unix), allow(dead_code))]
    base: PathBuf,
    #[cfg(unix)]
    running: Mutex<HashMap<u64, Running>>,
    #[cfg(not(unix))]
    running: Mutex<HashMap<u64, ()>>,
}

impl Proxies {
    /// Keeps the sockets under `base`, a folder no sandbox can reach.
    pub fn new(base: PathBuf) -> Self {
        Self { base, running: Mutex::default() }
    }


    #[cfg(unix)]
    fn folder(&self, workspace: u64) -> PathBuf {
        self.base.join(format!("docker-{workspace}"))
    }

    /// Starts the workspace's proxy, or starts it anew when what it allows has changed, and
    /// returns the folder of its socket.
    #[cfg(unix)]
    pub fn ensure(&self, scope: Scope) -> Result<PathBuf, String> {
        let folder = self.folder(scope.workspace);
        let mut running = self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if running.get(&scope.workspace).is_some_and(|running| running.scope == scope) && folder.join(SOCKET).exists() {
            return Ok(folder);
        }
        running.remove(&scope.workspace);
        let describe = |error: std::io::Error| format!("Cannot start the Docker proxy: {error}");
        private_folder(&folder).map_err(describe)?;
        let proxy = proxy::Proxy::start(&folder.join(SOCKET), scope.clone(), proxy::DaemonSocket::default()).map_err(describe)?;
        running.insert(scope.workspace, Running { scope, _proxy: proxy });
        Ok(folder)
    }

    #[cfg(not(unix))]
    pub fn ensure(&self, _scope: Scope) -> Result<PathBuf, String> {
        Err("Docker access needs a sandbox, which this system does not have.".to_owned())
    }

    /// Whether the workspace's proxy runs.
    pub fn is_running(&self, workspace: u64) -> bool {
        self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&workspace)
    }

    /// Stops the workspace's proxy: its sandboxes lose Docker at once.
    pub fn stop(&self, workspace: u64) {
        self.running.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&workspace);
    }
}

#[cfg(unix)]
fn private_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// The daemon's socket, or why there is none, for the user to see.
pub fn daemon() -> Result<PathBuf, String> {
    #[cfg(unix)]
    return proxy::DaemonSocket::default().path();
    #[cfg(not(unix))]
    Err("Docker access needs a sandbox, which this system does not have.".to_owned())
}

/// The folders a workspace's containers may mount, with their links resolved.
pub fn roots(project: &Path, writable: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    std::iter::once(project)
        .chain(writable.iter().map(PathBuf::as_path))
        .map(|folder| std::fs::canonicalize(folder).map_err(|error| format!("Cannot read {}: {error}", folder.display())))
        .collect()
}
