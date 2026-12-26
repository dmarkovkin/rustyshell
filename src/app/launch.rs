//! Starting terminals at a workspace's isolation level.

use std::path::{Path, PathBuf};

use super::{App, Tab};
use crate::sandbox::{self, Isolation, LinkMount, Policy};
use crate::shells::ShellCommand;
use crate::ssh::{Extras, SshBookmark};
use crate::ssh_config::SshConfig;
use crate::store::WorkspaceRecord;
use crate::tabs::Tabs;
use crate::terminal::{Launch, Terminal, TerminalId};

impl Tab {
    /// Whether its connection failed or broke, so another one can take its place.
    pub(super) fn lost(&self) -> bool {
        self.failed.is_some() && !self.adds_key
    }
}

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
        let Some(tab) = self.start_terminal(index, launch, None) else { return };
        self.show_terminal(index, tab);
    }

    /// Opens a terminal whose shell `sudo` starts. A sandbox has no such thing: an
    /// administrator's rights would lead out of it.
    pub(super) fn open_as_administrator(&mut self, shell: &ShellCommand) {
        self.close_forms();
        let Some(index) = self.active else { return };
        let record = &self.workspaces[index].record;
        if record.ssh.is_some() || record.isolation != Isolation::Full {
            return;
        }
        let Some(sudo) = crate::sudo::program() else {
            self.notice = Some("There is no sudo on this system.".to_owned());
            return;
        };
        if let Some(problem) = crate::sudo::problem(&sudo) {
            self.sudo_problem = Some(problem);
            return;
        }
        let command = crate::sudo::as_administrator(&sudo, shell);
        let Some(mut tab) = self.start_terminal(index, Launch { program: Some((command.program, command.args)), ..Launch::default() }, None) else { return };
        tab.admin = true;
        // Until the shell names itself. Git's commands are never typed into a shell of this name.
        tab.shell = format!("sudo {}", super::shell_menu::stem(&shell.program));
        tab.title.clone_from(&tab.shell);
        self.show_terminal(index, tab);
    }

    fn show_terminal(&mut self, index: usize, tab: Tab) {
        match &mut self.workspaces[index].tabs {
            Some(tabs) => tabs.push(tab),
            tabs @ None => *tabs = Some(Tabs::new(tab)),
        }
        self.sync_visibility();
    }

    /// Opens a terminal in which `ssh-add` asks for the passphrase of a bookmark's key. One that
    /// asks for a key already is shown instead.
    pub(super) fn add_key(&mut self, index: usize, key: &Path) {
        let asking = |tab: &Tab| tab.adds_key && tab.failed.is_none();
        if let Some(tabs) = &mut self.workspaces[index].tabs
            && let Some(place) = tabs.position(asking)
        {
            tabs.select(place);
            return self.sync_visibility();
        }
        let Some(mut tab) = self.start_terminal(index, Launch::default(), Some(key)) else { return };
        tab.name = Some(format!("Add {}", super::forms::key_label(key)));
        self.show_terminal(index, tab);
    }

    /// Connects again in the place of a terminal whose `ssh` ended with an error.
    pub(super) fn reconnect(&mut self, id: TerminalId) {
        let Some((index, place)) = self.locate(id) else { return };
        if !self.workspaces[index].tabs.as_ref().and_then(|tabs| tabs.iter().nth(place)).is_some_and(Tab::lost) {
            return;
        }
        let Some(mut fresh) = self.start_terminal(index, Launch::default(), None) else { return };
        if let Some(tabs) = &mut self.workspaces[index].tabs {
            let old = tabs.get_mut(place);
            fresh.name = old.name.take();
            *old = fresh;
        }
        self.notice = None;
        self.forget_terminals([id]);
        self.sync_visibility();
    }

    /// The folder where the terminals' `ssh` offer their connections. Whoever reaches into it can
    /// run programs on the servers, so it is the user's alone and none of the folders sandboxes see.
    fn connections(&self) -> PathBuf {
        let folder = self.hub.folder().join("ssh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder);
        }
        folder
    }

    /// Starts a terminal of a workspace, which for a bookmark connects, or gives a key to the agent.
    fn start_terminal(&mut self, index: usize, launch: Launch, adds: Option<&Path>) -> Option<Tab> {
        let id = self.next_terminal;
        let record = &self.workspaces[index].record;
        // ssh would pass over such a key quietly, before asking for its passphrase.
        if let Some(problem) = record.ssh.as_ref().and_then(|bookmark| bookmark.key.as_deref()).and_then(crate::ssh::key_problem) {
            self.launch_failed(index, problem);
            return None;
        }
        let directory: PathBuf = record.directory.clone();
        let chosen = self.shell.as_ref().map(|shell| (shell.program.clone(), shell.args.clone()));
        let extras = match (&record.ssh, super::forms::ssh_folder()) {
            (Some(_), Some(folder)) if adds.is_none() => Extras::suiting(&SshConfig::read(&folder), self.connections().join(id.to_string()), self.workspaces[index].missing_ports()),
            _ => Extras::default(),
        };
        let program = adds.map(crate::ssh_agent::adding).or_else(|| record.ssh.as_ref().map(|bookmark| bookmark.command(&extras))).or(launch.program).or(chosen);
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
                return None;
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
                Some(Tab { id, title, name: None, commands: Default::default(), shell, failed: None, adds_key: adds.is_some(), admin: false, socket: extras.socket, ports: extras.forwards, busy: false, asked: 0, typed: crate::usage::now_millis(), since: std::time::Instant::now(), terminal })
            }
            Err(error) => {
                self.hub.remove(id);
                self.launch_failed(index, format!("Cannot open a terminal: {error}"));
                self.stop_unused_docker(index);
                None
            }
        }
    }

}
