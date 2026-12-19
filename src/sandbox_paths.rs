//! Which folders a sandbox may be given: never the home, the settings, or what runs outside.

use std::path::{Path, PathBuf};

use super::Policy;

/// A project that contains the home would bring all of it into a sandbox.
pub fn contains_home(project: &Path, home: &Path) -> bool {
    home.starts_with(project)
}

/// Folders of the home whose contents run outside a sandbox: settings with hooks and autostart
/// entries, shell startup files, programs on the `PATH`, toolchains, browser profiles with their
/// extensions, and keys. A sandbox that could write to one of them would reach the user's
/// ordinary terminals.
const PROTECTED_IN_HOME: [&str; 29] = [
    ".config",
    ".local",
    ".ssh",
    ".gnupg",
    ".cargo",
    ".rustup",
    ".claude",
    "bin",
    ".mozilla",
    ".thunderbird",
    ".var",
    ".vscode",
    ".vscode-server",
    ".cursor",
    ".codex",
    ".nvm",
    ".bun",
    ".deno",
    ".npm-global",
    ".volta",
    ".pyenv",
    ".rbenv",
    ".sdkman",
    ".nix-profile",
    ".oh-my-zsh",
    ".zsh",
    ".docker",
    ".kube",
    "go/bin",
];

/// The same on Windows: the profile's application data holds the settings of most programs and
/// the startup folder, and PowerShell runs the profiles in the documents.
const PROTECTED_ON_WINDOWS: [&str; 3] = ["AppData", "Documents\\PowerShell", "Documents\\WindowsPowerShell"];

fn protected_in_home() -> impl Iterator<Item = &'static str> {
    let windows: &[&str] = if cfg!(windows) { &PROTECTED_ON_WINDOWS } else { &[] };
    PROTECTED_IN_HOME.iter().chain(windows).copied()
}

/// The folder of the session's sockets, such as the desktop bus and the display: whoever writes
/// to them acts as the user outside any sandbox.
fn runtime_folder() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// The path with links resolved as far as it exists, so a home behind a link still compares
/// equal to a project the user chose through it.
fn resolved(path: &Path) -> PathBuf {
    let mut existing = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = std::fs::canonicalize(existing) {
            return rest.iter().rev().fold(real, |path, name| path.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn overlaps(first: &Path, second: &Path) -> bool {
    first.starts_with(second) || second.starts_with(first)
}

/// The folder of rustyshell's own that `path` overlaps, if any. `path` is resolved already.
fn overlapped_settings(path: &Path, settings: &[PathBuf]) -> Option<PathBuf> {
    settings.iter().map(|folder| resolved(folder)).find(|folder| overlaps(path, folder))
}

/// Whether a folder may be a sandbox's project, where everything inside can write.
///
/// `settings` are the folder of `state.json`, which holds every workspace's level and the shell
/// new tabs run, and the folder of the sandboxes' private homes. A sandbox that could change
/// them would run its next terminal outside, or read what another sandbox keeps.
pub fn check_project_folder(project: &Path, home: &Path, settings: &[PathBuf]) -> Result<(), String> {
    let (project, home) = (resolved(project), resolved(home));
    if contains_home(&project, &home) {
        return Err(format!("{} contains your home folder, so it cannot be isolated.", project.display()));
    }
    if let Some(settings) = overlapped_settings(&project, settings) {
        return Err(format!(
            "{} overlaps {}, where rustyshell keeps its settings or the sandboxes' homes, so it cannot be isolated.",
            project.display(),
            settings.display()
        ));
    }
    // Either way round: a project holding one of these folders could write to it as well.
    if let Some(folder) = protected_in_home().map(|name| home.join(name)).find(|folder| overlaps(&project, folder)) {
        return Err(format!(
            "{} overlaps {}, whose files run outside sandboxes, so it cannot be isolated.",
            project.display(),
            folder.display()
        ));
    }
    if let Some(runtime) = runtime_folder().map(|folder| resolved(&folder)).filter(|runtime| overlaps(&project, runtime)) {
        return Err(format!(
            "{} overlaps {}, where the session's sockets live, so it cannot be isolated.",
            project.display(),
            runtime.display()
        ));
    }
    Ok(())
}

/// Credentials of the home, which no sandbox may read.
const CREDENTIALS_IN_HOME: [&str; 10] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".docker",
    ".netrc",
    ".password-store",
    ".config/gh",
    ".local/share/keyrings",
    ".mozilla",
];

/// Windows keeps credentials and their keys under Microsoft's folders of the application data,
/// and browsers their profiles beside them.
const CREDENTIALS_ON_WINDOWS: [&str; 5] = [
    "AppData\\Roaming\\Microsoft",
    "AppData\\Local\\Microsoft",
    "AppData\\Local\\Google",
    "AppData\\Roaming\\Mozilla",
    "AppData\\Local\\BraveSoftware",
];

fn credentials_in_home() -> impl Iterator<Item = &'static str> {
    let windows: &[&str] = if cfg!(windows) { &CREDENTIALS_ON_WINDOWS } else { &[] };
    CREDENTIALS_IN_HOME.iter().chain(windows).copied()
}

/// Whether a folder or file may be shared read-only with every sandbox.
///
/// The settings hold the plain values of every workspace's variables and the private homes of
/// offline workspaces, which would become a channel to the network. Credentials are refused,
/// and so is a folder that holds any of them.
pub fn check_read_only_path(path: &Path, home: &Path, settings: &[PathBuf]) -> Result<(), String> {
    let (path, home) = (resolved(path), resolved(home));
    if contains_home(&path, &home) {
        return Err(format!("{} would show sandboxes your whole home.", path.display()));
    }
    if let Some(settings) = overlapped_settings(&path, settings) {
        return Err(format!("{} overlaps {}, where rustyshell keeps its settings or the sandboxes' homes.", path.display(), settings.display()));
    }
    if let Some(secret) = credentials_in_home().map(|name| home.join(name)).find(|secret| overlaps(&path, secret)) {
        return Err(format!("{} would show sandboxes the credentials in {}.", path.display(), secret.display()));
    }
    Ok(())
}

/// Whether a folder may be changed by a workspace's sandbox besides its project.
///
/// Everything inside can write there, so the rules are the project's, and credentials stay out
/// as for paths every sandbox reads. A folder that overlaps the project would only repeat it.
pub fn check_writable_folder(folder: &Path, project: &Path, home: &Path, settings: &[PathBuf]) -> Result<(), String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder.", folder.display()));
    }
    check_project_folder(folder, home, settings).map_err(|error| error.replace("cannot be isolated", "cannot be shared"))?;
    check_read_only_path(folder, home, settings)?;
    if overlaps(&resolved(folder), &resolved(project)) {
        return Err(format!("{} overlaps the project folder.", folder.display()));
    }
    Ok(())
}

pub(super) fn check_project(policy: &Policy<'_>) -> Result<(), String> {
    check_project_folder(policy.project, policy.real_home, policy.settings)?;
    // Checked again at each start, as the folder could have changed since it was chosen.
    for folder in policy.writable {
        check_writable_folder(folder, policy.project, policy.real_home, policy.settings)
            .map_err(|error| format!("{error} Remove it in the workspace's access window."))?;
    }
    // A path listed by an earlier version is checked again, and stops the start rather than
    // being left out quietly.
    for path in policy.read_only {
        check_read_only_path(path, policy.real_home, policy.settings)
            .map_err(|error| format!("{error} Remove it in Settings under Read-only in sandboxes."))?;
    }
    Ok(())
}

/// Folders under the home where tools keep their own state, such as Go's module cache in
/// `~/go/pkg`. A layer over a project's parents starts below them, so they keep working.
const TOOL_FOLDERS_IN_HOME: [&str; 1] = ["go"];

/// The folders the sandbox makes itself, which a project's parents can be on: the private home,
/// the empty temporary ones, and the root. The system's own folders hold real ones, read-only.
const MADE_FOLDERS: [&str; 3] = ["/tmp", "/var", "/run"];

/// The paths a project appears at inside a sandbox: as it was chosen, which the terminal starts
/// in; with its links resolved; and under the home as `$HOME` spells it. Outside they all lead to
/// the same folder, and a program may use any of them, so inside they all must too. Otherwise a
/// path that misses the project lands in the private home and quietly makes a second copy.
pub(super) fn spellings(project: &Path, home: &Path) -> Vec<PathBuf> {
    let homes = [home.to_path_buf(), resolved(home)];
    let mut candidates = Vec::new();
    for path in [project.to_path_buf(), resolved(project)] {
        // A path in the home, under each of the home's names.
        let inside = homes.iter().find_map(|home| path.strip_prefix(home).ok().map(Path::to_path_buf));
        candidates.extend(inside.into_iter().flat_map(|inside| homes.iter().map(move |home| home.join(&inside))));
        candidates.push(path);
    }
    let mut found = vec![project.to_path_buf()];
    for spelling in candidates {
        // Where the system shows its own folders, a path the project is not at has nowhere to go.
        let system = super::SYSTEM_FOLDERS.iter().chain(&super::SYSTEM_LINKS).any(|folder| spelling.starts_with(folder));
        if !system && !found.contains(&spelling) {
            found.push(spelling);
        }
    }
    found
}

/// The highest folder above `spelling` that exists in the sandbox only to hold the project.
///
/// Such parents would come from the private home or from the sandbox's own empty folders, which
/// take writes: a program that steps out of the project, as with `../copy` or a worktree beside
/// it, would leave its work where nothing outside sees it, and believe it done. An empty
/// read-only layer there makes such a write fail at once. The home itself and the folders tools
/// keep their state in stay writable.
pub(super) fn layer(spelling: &Path, home: &Path) -> Option<PathBuf> {
    let base = if spelling.starts_with(home) {
        home
    } else if super::SYSTEM_FOLDERS.iter().chain(&super::SYSTEM_LINKS).chain(&["/proc", "/dev"]).any(|folder| spelling.starts_with(folder)) {
        return None;
    } else {
        MADE_FOLDERS.iter().map(Path::new).find(|folder| spelling.starts_with(folder)).unwrap_or(Path::new("/"))
    };
    let names: Vec<_> = spelling.strip_prefix(base).ok()?.components().collect();
    let kept = |name: &std::path::Component<'_>| {
        let name = name.as_os_str().to_string_lossy();
        base == home && (name.starts_with('.') || TOOL_FOLDERS_IN_HOME.contains(&name.as_ref()))
    };
    let top = names.iter().position(|name| !kept(name))?;
    // The project itself is no parent.
    (top + 1 < names.len()).then(|| names[..=top].iter().fold(base.to_path_buf(), |path, name| path.join(name)))
}

/// The layers for all of a project's paths, outermost only, as one covers what is below it.
pub(super) fn layers(spellings: &[PathBuf], home: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = spellings.iter().filter_map(|spelling| layer(spelling, home)).collect();
    found.sort_by_key(|layer| layer.components().count());
    let mut outermost: Vec<PathBuf> = Vec::new();
    for layer in found {
        if !outermost.iter().any(|outer| layer.starts_with(outer)) {
            outermost.push(layer);
        }
    }
    outermost
}
