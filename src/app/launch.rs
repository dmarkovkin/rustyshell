//! Starting terminals at a workspace's isolation level.

use std::path::PathBuf;

use super::{App, Tab};
use crate::sandbox::{self, Isolation, LinkMount, Policy};
use crate::ssh::SshBookmark;
use crate::store::WorkspaceRecord;
use crate::tabs::Tabs;
use crate::terminal::{Launch, Terminal};

impl App {
    /// Applies a workspace's isolation. A failure must stop the launch, never weaken it.
    ///
    /// Only terminals get Docker: its proxy lives as long as the workspace has one, and a git
    /// command read in the background needs none.
    ///
    /// The workspace's variables are set here, last, so their references read what the terminal
    /// gets anyway: inside a sandbox, what the sandbox makes.
    pub(super) fn isolate(&self, record: &WorkspaceRecord, mut launch: Launch, link: Option<LinkMount<'_>>, terminal: bool) -> Result<Launch, String> {
        if record.isolation == Isolation::Full {
            crate::environment::apply(&record.env, &mut launch.env, crate::environment::host_variable, cfg!(windows));
            return Ok(launch);
        }
        if !Isolation::available().contains(&record.isolation) {
            return Err("This system cannot run sandboxes. Choose Full in the level menu.".to_owned());
        }
        let home = sandbox::real_home().ok_or("The home folder is not set.")?;
        let private_home = self.store.private_home(record.id, record.isolation);
        let docker = if terminal { self.docker_folder(record)? } else { None };
        let policy = Policy {
            isolation: record.isolation,
            project: &record.directory,
            real_home: &home,
            private_home: &private_home,
            settings: &self.store.protected(),
            read_only: &self.sandbox_read_only,
            writable: &record.access.writable,
            docker: docker.as_deref(),
            env: &launch.env.clone(),
            variables: &record.env,
            blocked: &record.access.blocked,
            local_network: record.access.local_network,
            localhost: record.access.localhost,
            link,
        };
        sandbox::wrap(launch, &policy)
    }

    /// The folder of the workspace's Docker proxy, started for it when it has Docker on.
    pub(super) fn docker_folder(&self, record: &WorkspaceRecord) -> Result<Option<PathBuf>, String> {
        if !record.access.docker_at(record.isolation) {
            return Ok(None);
        }
        // Containers mount what the sandbox may write, so those folders pass the sandbox's checks
        // first, as they are now.
        let home = sandbox::real_home().ok_or("The home folder is not set.")?;
        sandbox::check_project_folder(&record.directory, &home, &self.store.protected())?;
        for folder in &record.access.writable {
            sandbox::check_writable_folder(folder, &record.directory, &home, &self.store.protected())?;
        }
        let roots = crate::docker::roots(&record.directory, &record.access.writable)?;
        self.docker.ensure(crate::docker::Scope { workspace: record.id, roots }).map(Some)
    }

    /// Brings a running Docker proxy in line with its workspace's access, or stops it. One that
    /// does not run waits for the workspace's next terminal.
    pub(super) fn refresh_docker(&self, id: u64) {
        if !self.docker.is_running(id) {
            return;
        }
        let record = self.workspaces.iter().map(|workspace| &workspace.record).find(|record| record.id == id);
        match record.filter(|record| record.access.docker_at(record.isolation)) {
            Some(record) if self.docker_folder(record).is_ok() => {}
            _ => self.docker.stop(id),
        }
    }

    /// Stops the Docker proxy of a workspace that has no terminal left to use it. Its next
    /// terminal starts it again.
    pub(super) fn stop_unused_docker(&self, index: usize) {
        let workspace = &self.workspaces[index];
        if workspace.tabs.is_none() {
            self.docker.stop(workspace.record.id);
        }
    }

    /// Tells why a terminal did not start: in its place, or in the top bar when others show there.
    fn launch_failed(&mut self, index: usize, reason: String) {
        if self.workspaces[index].tabs.is_some() {
            self.notice = Some(reason.clone());
        }
        self.workspaces[index].error = Some(reason);
    }

    /// Starts a terminal in the active workspace's folder.
    pub(super) fn open_terminal(&mut self, launch: Launch) {
        let Some(index) = self.active else { return };
        let id = self.next_terminal;
        let record = &self.workspaces[index].record;
        // ssh would pass over such a key quietly, before asking for its passphrase.
        if let Some(problem) = record.ssh.as_ref().and_then(|bookmark| bookmark.key.as_deref()).and_then(crate::ssh::key_problem) {
            self.launch_failed(index, problem);
            return;
        }
        let directory: PathBuf = record.directory.clone();
        let chosen = self.shell.as_ref().map(|shell| (shell.program.clone(), shell.args.clone()));
        let program = record.ssh.as_ref().map(SshBookmark::command).or(launch.program).or(chosen);
        let shell = program.as_ref().map_or_else(sandbox::login_shell, |(program, _)| program.clone());
        let shell = PathBuf::from(&shell).file_stem().map_or(shell.clone(), |stem| super::tab_name::shell_name(&stem.to_string_lossy()));
        // What the launch brings comes first; the workspace's own variables are set over it when
        // it is isolated.
        let mut launch = Launch { program, directory: Some(directory), env: launch.env };
        let sandboxed = record.isolation != Isolation::Full && record.ssh.is_none();
        let link = self.prepare_link(id, sandboxed);
        if let (false, Some((folder, commands))) = (sandboxed, &link) {
            Self::link_environment(&mut launch, folder, commands);
        }
        let mount = Self::link_mount(link.as_ref()).filter(|_| sandboxed);
        let launch = match self.isolate(record, launch, mount, true) {
            Ok(launch) => launch,
            Err(error) => {
                self.hub.remove(id);
                self.launch_failed(index, error);
                self.stop_unused_docker(index);
                return;
            }
        };
        // A sandbox's home that did not exist when the user asked for Claude Code's usage.
        if sandboxed && self.claude_usage {
            let _ = crate::usage::install(&self.store.private_home(record.id, record.isolation), false);
        }
        match Terminal::spawn(id, launch, self.sender.clone()) {
            Ok(terminal) => {
                self.workspaces[index].error = None;
                self.next_terminal += 1;
                let title = self.workspaces[index].record.ssh.as_ref().map(SshBookmark::label);
                // Until the program names itself, the tab shows the shell.
                let title = title.unwrap_or_else(|| shell.clone());
                let tab = Tab { id, title, name: None, commands: Default::default(), shell, failed: None, busy: false, asked: 0, typed: crate::usage::now_millis(), since: std::time::Instant::now(), terminal };
                match &mut self.workspaces[index].tabs {
                    Some(tabs) => tabs.push(tab),
                    tabs @ None => *tabs = Some(Tabs::new(tab)),
                }
                self.sync_visibility();
            }
            Err(error) => {
                self.hub.remove(id);
                self.launch_failed(index, format!("Cannot open a terminal: {error}"));
                self.stop_unused_docker(index);
            }
        }
    }

}
