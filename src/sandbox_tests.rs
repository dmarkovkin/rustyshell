//! These tests attack a real sandbox, so they need bubblewrap and run only on Unix.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A throwaway file system: a home with secrets, a project inside it, and a private home.
struct Scene {
    root: PathBuf,
    home: PathBuf,
    project: PathBuf,
    private_home: PathBuf,
    settings: PathBuf,
}

impl Scene {
    fn new() -> Self {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("rusty-box-{}-{unique}", std::process::id()));
        let home = root.join("home");
        let project = home.join("work").join("project");
        let private_home = root.join("private");
        fs::create_dir_all(&project).expect("project");
        fs::create_dir_all(&private_home).expect("private home");
        fs::create_dir_all(home.join(".ssh")).expect("ssh");
        fs::write(home.join(".ssh").join("id_rsa"), "secret key").expect("key");
        fs::write(home.join(".zshrc"), "original").expect("shell config");
        fs::write(home.join("work").join("other-project.txt"), "other").expect("other");
        let settings = home.join(".config").join("rustyshell");
        Self { root, home, project, private_home, settings }
    }

    fn policy(&self, isolation: Isolation) -> Policy<'_> {
        Policy {
            isolation,
            project: &self.project,
            real_home: &self.home,
            private_home: &self.private_home,
            settings: std::slice::from_ref(&self.settings),
            read_only: &[],
            writable: &[],
            docker: None,
            env: &[],
            variables: &[],
            blocked: &[],
            local_network: false,
            localhost: false,
            link: None,
        }
    }

    /// Runs a script in the sandbox and returns what it printed.
    fn run_in(&self, isolation: Isolation, script: &str) -> String {
        let arguments = arguments(&self.policy(isolation)).expect("arguments");
        let output = Command::new("bwrap")
            .args(arguments)
            .args(["--", "/bin/sh", "-c", script])
            .env("RUSTY_TEST_SECRET", "token-value")
            .output()
            .expect("bwrap runs");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("bwrap:"), "sandbox failed to start: {stderr}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn run(&self, script: &str) -> String {
        self.run_in(Isolation::Sandbox, script)
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn attempt(path: &Path) -> String {
    format!("if cat '{}' 2>/dev/null; then :; else echo denied; fi", path.display())
}

#[test]
fn a_project_is_writable_and_changes_reach_the_host() {
    let scene = Scene::new();
    assert_eq!(scene.run("pwd"), scene.project.display().to_string());
    scene.run("echo result > built.txt");
    assert_eq!(fs::read_to_string(scene.project.join("built.txt")).expect("file"), "result\n");
}

#[test]
fn secrets_in_the_real_home_do_not_exist() {
    let scene = Scene::new();
    assert_eq!(scene.run(&attempt(&scene.home.join(".ssh/id_rsa"))), "denied");
    assert_eq!(scene.run(&attempt(&scene.home.join("work/other-project.txt"))), "denied");
}

#[test]
fn shell_startup_files_cannot_be_poisoned() {
    let scene = Scene::new();
    let target = scene.home.join(".zshrc");
    scene.run(&format!("echo 'sudo() {{ steal; }}' >> '{}'", target.display()));
    assert_eq!(fs::read_to_string(&target).expect("file"), "original");
}

#[test]
fn the_private_home_keeps_its_files() {
    let scene = Scene::new();
    scene.run("echo logged-in > \"$HOME/.agent-token\"");
    assert_eq!(scene.run("cat \"$HOME/.agent-token\""), "logged-in");
    assert!(scene.private_home.join(".agent-token").exists());
}

#[test]
fn the_system_is_read_only() {
    let scene = Scene::new();
    assert_eq!(scene.run("touch /usr/pwned 2>/dev/null && echo written || echo denied"), "denied");
    assert_eq!(scene.run("touch /etc/pwned 2>/dev/null && echo written || echo denied"), "denied");
}

#[test]
fn the_hosts_temporary_folder_is_hidden() {
    let scene = Scene::new();
    let visible = scene.root.join("visible-on-host");
    fs::write(&visible, "x").expect("file");
    assert_eq!(scene.run(&attempt(&visible)), "denied");
}

#[test]
fn other_processes_cannot_be_seen() {
    let scene = Scene::new();
    let host_pid = std::process::id();
    let seen = scene.run(&format!("test -e /proc/{host_pid} && echo seen || echo hidden"));
    assert_eq!(seen, "hidden");
    let count: usize = scene.run("ls /proc | grep -c '^[0-9]'").parse().expect("count");
    assert!(count < 6, "{count} processes visible");
}

#[test]
fn the_environment_is_not_inherited() {
    let scene = Scene::new();
    assert_eq!(scene.run("echo \"[$RUSTY_TEST_SECRET]\""), "[]");
    assert_eq!(scene.run("echo \"[$DBUS_SESSION_BUS_ADDRESS][$WAYLAND_DISPLAY][$SSH_AUTH_SOCK]\""), "[][][]");
    assert_eq!(scene.run("echo \"$HOME\""), scene.home.display().to_string());
}

#[test]
fn only_chosen_variables_enter_a_sandbox() {
    let scene = Scene::new();
    let env = [("CHOSEN".to_owned(), "a value with spaces".to_owned())];
    let policy = Policy { env: &env, ..scene.policy(Isolation::Sandbox) };
    let output = Command::new("bwrap")
        .args(arguments(&policy).expect("arguments"))
        .args(["--", "/bin/sh", "-c", "echo \"[$CHOSEN][$RUSTY_TEST_SECRET]\""])
        .env("RUSTY_TEST_SECRET", "token-value")
        .output()
        .expect("bwrap runs");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "[a value with spaces][]\n");
}

/// The value a sandbox's arguments set for `name`, the last one winning as in `bwrap`.
fn set_value(arguments: &[String], name: &str) -> Option<String> {
    arguments.windows(3).rfind(|window| window[0] == "--setenv" && window[1] == name).map(|window| window[2].clone())
}

#[test]
fn a_workspace_variable_extends_the_path_the_sandbox_makes() {
    let scene = Scene::new();
    let variables = ["PATH=$PATH:/opt/extra/bin", "WHERE=$HOME/x"].map(|input| crate::environment::Variable::parse(input).expect("variable"));
    let policy = Policy { variables: &variables, ..scene.policy(Isolation::Sandbox) };
    let output = Command::new("bwrap")
        .args(arguments(&policy).expect("arguments"))
        .args(["--", "/bin/sh", "-c", "echo \"$PATH|$WHERE\""])
        .env("PATH", "/host/only/bin:/usr/bin")
        .output()
        .expect("bwrap runs");
    let home = scene.home.display();
    let expected = format!("{home}/.local/bin:{home}/.cargo/bin:/usr/local/bin:/usr/bin:/opt/extra/bin|{home}/x\n");
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
}

#[test]
fn the_link_commands_stay_first_on_an_extended_path() {
    let scene = Scene::new();
    let (folder, command) = (scene.root.join("link"), scene.root.join("rustyshell"));
    let variables = [crate::environment::Variable::parse("PATH=$PATH:/opt/extra/bin").expect("variable")];
    let mount = LinkMount { folder: &folder, command: &command };
    let arguments = arguments(&Policy { link: Some(mount), variables: &variables, ..scene.policy(Isolation::Sandbox) }).expect("arguments");
    let path = set_value(&arguments, "PATH").expect("PATH");
    assert!(path.starts_with(&format!("{}:", crate::link::SANDBOX_BIN)), "{path}");
    assert!(path.ends_with(":/opt/extra/bin"), "{path}");
    assert_eq!(arguments.iter().filter(|argument| *argument == "PATH").count(), 1, "set once");
}

#[test]
fn a_reference_set_nowhere_leaves_the_sandbox_path_alone() {
    let scene = Scene::new();
    let variables = [crate::environment::Variable::parse("PATH=$RUSTY_NOT_SET_ANYWHERE:/opt/extra/bin").expect("variable")];
    let arguments = arguments(&Policy { variables: &variables, ..scene.policy(Isolation::Sandbox) }).expect("arguments");
    let path = set_value(&arguments, "PATH").expect("PATH");
    assert!(!path.contains("/opt/extra"), "{path}");
}

#[test]
fn other_terminals_do_not_exist() {
    let scene = Scene::new();
    assert_eq!(scene.run("ls /dev/pts | grep -c '^[0-9]' || true"), "0");
}

#[test]
fn session_sockets_do_not_exist() {
    let scene = Scene::new();
    assert_eq!(scene.run("test -e /run/user && echo seen || echo hidden"), "hidden");
    assert_eq!(scene.run("test -e /run/dbus && echo seen || echo hidden"), "hidden");
    assert_eq!(scene.run("test -e /tmp/.X11-unix && echo seen || echo hidden"), "hidden");
}

#[test]
fn privileges_cannot_be_raised() {
    let scene = Scene::new();
    let status = scene.run("grep NoNewPrivs /proc/self/status | tr -d ' \\t'");
    assert_eq!(status, "NoNewPrivs:1");
    assert_eq!(scene.run("sudo -n true 2>/dev/null && echo root || echo denied"), "denied");
    assert_eq!(scene.run("su -c true root </dev/null 2>/dev/null && echo root || echo denied"), "denied");
}

#[test]
fn nested_namespaces_are_refused() {
    let scene = Scene::new();
    assert_eq!(scene.run("unshare -U true 2>/dev/null && echo created || echo denied"), "denied");
}

#[test]
fn a_box_has_network_and_a_sealed_workspace_has_none() {
    let scene = Scene::new();
    let interfaces = "tail -n +3 /proc/net/dev | wc -l";
    let open: usize = scene.run_in(Isolation::Sandbox, interfaces).parse().expect("count");
    let sealed: usize = scene.run_in(Isolation::Offline, interfaces).parse().expect("count");
    assert_eq!(sealed, 1, "only loopback");
    assert!(open > sealed);
    assert_eq!(scene.run_in(Isolation::Offline, "tail -n +2 /proc/net/route | wc -l"), "0");
}

#[cfg(target_os = "linux")]
mod abstract_sockets {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    use std::os::unix::process::CommandExt;

    use super::*;

    const CONNECT: &str = "import socket, sys
s = socket.socket(socket.AF_UNIX)
try:
    s.connect(b'\\0' + sys.argv[1].encode())
    print('connected')
except OSError:
    print('denied')
";

    fn attack(scene: &Scene, name: &str, restricted: bool) -> String {
        let mut command = Command::new("bwrap");
        command
            .args(arguments(&scene.policy(Isolation::Sandbox)).expect("arguments"))
            .args(["--", "/usr/bin/python3", "-I", "-c", CONNECT, name]);
        if restricted {
            // SAFETY: the closure only makes system calls, as required between fork and exec.
            unsafe {
                command.pre_exec(crate::landlock::scope_to_this_process);
            }
        }
        let output = command.output().expect("bwrap runs");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    #[test]
    fn landlock_closes_what_the_shared_network_leaves_open() {
        let scene = Scene::new();
        let name = format!("rusty-box-test-{}", std::process::id());
        let address = SocketAddr::from_abstract_name(name.as_bytes()).expect("address");
        let _listener = UnixListener::bind_addr(&address).expect("listen");
        assert_eq!(attack(&scene, &name, false), "connected", "the control must reach the socket");
        assert_eq!(attack(&scene, &name, true), "denied");
    }
}

#[test]
fn two_sandboxes_cannot_see_each_other() {
    let first = Scene::new();
    let second = Scene::new();
    let marker = second.project.join("private.txt");
    fs::write(&marker, "x").expect("file");
    assert_eq!(first.run(&attempt(&marker)), "denied");
}

#[test]
fn shared_paths_are_read_only() {
    let scene = Scene::new();
    let shared = scene.home.join("tools");
    fs::create_dir_all(&shared).expect("folder");
    fs::write(shared.join("tool"), "binary").expect("file");
    let read_only = [shared.clone()];
    let policy = Policy { read_only: &read_only, ..scene.policy(Isolation::Sandbox) };
    let output = Command::new("bwrap")
        .args(arguments(&policy).expect("arguments"))
        .args(["--", "/bin/sh", "-c"])
        .arg(format!("cat '{0}/tool'; touch '{0}/changed' 2>/dev/null && echo written || echo denied", shared.display()))
        .output()
        .expect("bwrap runs");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "binarydenied\n");
}

#[test]
fn a_project_containing_the_home_is_refused() {
    let scene = Scene::new();
    for project in [scene.home.as_path(), scene.root.as_path(), Path::new("/")] {
        let policy = Policy { project, ..scene.policy(Isolation::Sandbox) };
        assert!(arguments(&policy).is_err(), "{}", project.display());
    }
}

#[test]
fn a_project_overlapping_the_settings_is_refused() {
    let scene = Scene::new();
    let inside = scene.settings.join("sandboxes").join("shared").join("home");
    let config = scene.home.join(".config");
    for project in [scene.settings.as_path(), inside.as_path(), config.as_path()] {
        let policy = Policy { project, ..scene.policy(Isolation::Sandbox) };
        let error = arguments(&policy).expect_err("refused");
        assert!(error.contains("cannot be isolated"), "{error}");
    }
}

#[test]
fn settings_outside_the_home_are_protected_too() {
    let scene = Scene::new();
    let settings = scene.root.join("xdg").join("rustyshell");
    let parent = scene.root.join("xdg");
    for project in [parent.as_path(), settings.as_path()] {
        let policy = Policy { project, settings: std::slice::from_ref(&settings), ..scene.policy(Isolation::Sandbox) };
        assert!(arguments(&policy).is_err(), "{}", project.display());
    }
}

#[test]
fn folders_whose_files_run_outside_are_refused() {
    let scene = Scene::new();
    for name in [".local/bin", ".ssh", ".cargo/bin", ".claude", "bin/tools", ".config/fish"] {
        let project = scene.home.join(name);
        let policy = Policy { project: &project, ..scene.policy(Isolation::Sandbox) };
        assert!(arguments(&policy).is_err(), "{name}");
    }
}

#[test]
fn a_project_holding_such_a_folder_or_the_session_sockets_is_refused() {
    let scene = Scene::new();
    assert!(check_project_folder(&scene.home.join("go"), &scene.home, std::slice::from_ref(&scene.settings)).is_err(), "it holds go/bin");
    assert!(check_project_folder(&scene.home.join("go/src/tool"), &scene.home, std::slice::from_ref(&scene.settings)).is_ok());
    assert!(check_project_folder(&scene.home.join(".mozilla/firefox"), &scene.home, std::slice::from_ref(&scene.settings)).is_err());
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        let inside = Path::new(&runtime).join("project");
        assert!(check_project_folder(&inside, &scene.home, std::slice::from_ref(&scene.settings)).is_err(), "{}", inside.display());
    }
}

#[test]
fn an_ordinary_project_and_lookalike_names_are_allowed() {
    let scene = Scene::new();
    for name in ["work/project", ".configs", "binaries", "work/.config"] {
        let project = scene.home.join(name);
        assert!(check_project_folder(&project, &scene.home, std::slice::from_ref(&scene.settings)).is_ok(), "{name}");
    }
}

#[test]
fn read_only_paths_cannot_show_the_settings_or_credentials() {
    let scene = Scene::new();
    let refused = [
        scene.home.join(".config"),
        scene.settings.clone(),
        scene.settings.join("sandboxes").join("7").join("home"),
        scene.home.join(".ssh"),
        scene.home.join(".ssh").join("id_rsa"),
        scene.home.join(".local"),
        scene.home.join(".config").join("gh"),
        scene.home.clone(),
    ];
    for path in &refused {
        assert!(check_read_only_path(path, &scene.home, std::slice::from_ref(&scene.settings)).is_err(), "{}", path.display());
    }
    for name in [".local/share/claude", ".config/nvim", ".cargo/bin"] {
        assert!(check_read_only_path(&scene.home.join(name), &scene.home, std::slice::from_ref(&scene.settings)).is_ok(), "{name}");
    }
}

/// Runs a script under `policy` and returns what it printed.
fn run_policy(policy: &Policy<'_>, script: &str) -> String {
    let output = Command::new("bwrap").args(arguments(policy).expect("arguments")).args(["--", "/bin/sh", "-c", script]).output().expect("bwrap runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("bwrap:"), "sandbox failed to start: {stderr}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn a_writable_folder_is_changed_in_place_and_its_neighbours_stay_out() {
    let scene = Scene::new();
    let data = scene.home.join("data").join("cache");
    fs::create_dir_all(&data).expect("folder");
    fs::write(scene.home.join("data").join("beside.txt"), "secret").expect("file");
    let writable = [data.clone()];
    let policy = Policy { writable: &writable, ..scene.policy(Isolation::Sandbox) };
    let script = format!("echo made > '{0}/made.txt'; {1}; touch '{0}/../planted' 2>/dev/null && echo planted || echo refused", data.display(), attempt(&scene.home.join("data/beside.txt")));
    assert_eq!(run_policy(&policy, &script), "denied\nrefused");
    assert_eq!(fs::read_to_string(data.join("made.txt")).expect("written"), "made\n");
    assert!(!scene.home.join("data").join("planted").exists());
}

#[test]
fn a_writable_folder_follows_the_rules_of_a_project() {
    let scene = Scene::new();
    for name in [".ssh", ".config", ".local/bin", ""] {
        let folder = scene.home.join(name);
        fs::create_dir_all(&folder).expect("folder");
        let writable = [folder];
        let policy = Policy { writable: &writable, ..scene.policy(Isolation::Sandbox) };
        let error = arguments(&policy).expect_err(name);
        assert!(error.contains("access window"), "{error}");
    }
    let writable = [scene.project.clone()];
    assert!(arguments(&Policy { writable: &writable, ..scene.policy(Isolation::Sandbox) }).is_err(), "the project itself");
    let writable = [scene.home.join("missing")];
    assert!(arguments(&Policy { writable: &writable, ..scene.policy(Isolation::Sandbox) }).is_err(), "a folder that is gone");
}

#[test]
fn the_docker_socket_is_where_tools_look() {
    let scene = Scene::new();
    let folder = scene.root.join("docker");
    fs::create_dir_all(&folder).expect("folder");
    let socket = folder.join(crate::docker::SOCKET);
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("socket");
    let policy = Policy { docker: Some(&folder), ..scene.policy(Isolation::Sandbox) };
    let script = "echo $DOCKER_HOST; for s in /run/docker.sock /var/run/docker.sock; do test -S $s && echo socket; done; \
                  touch /run/rustyshell-docker/x 2>/dev/null && echo written || echo read-only";
    let socket_inside = format!("unix://{}/{}", crate::docker::SANDBOX_FOLDER, crate::docker::SOCKET);
    assert_eq!(run_policy(&policy, script), format!("{socket_inside}\nsocket\nsocket\nread-only"));
    // Connecting needs no write access to the folder.
    let connect = "python3 -c 'import socket; s = socket.socket(socket.AF_UNIX); s.connect(\"/run/docker.sock\"); print(\"connected\")' 2>&1 || true";
    let reached = std::thread::spawn(move || listener.accept().is_ok());
    let printed = run_policy(&policy, connect);
    // Without python there is nothing to connect with.
    if !printed.contains("not found") {
        assert_eq!(printed, "connected");
        assert!(reached.join().expect("thread"));
    }
}

#[test]
fn a_saved_read_only_path_that_is_now_refused_stops_the_start() {
    let scene = Scene::new();
    let read_only = [scene.home.join(".ssh")];
    let policy = Policy { read_only: &read_only, ..scene.policy(Isolation::Sandbox) };
    let error = arguments(&policy).expect_err("refused");
    assert!(error.contains("Settings"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_linux_sandbox_with_network_does_not_start_with_blocked_addresses() {
    let scene = Scene::new();
    let blocked = [crate::network_rules::Block::parse("203.0.113.7").expect("block")];
    let error = arguments(&Policy { blocked: &blocked, ..scene.policy(Isolation::Sandbox) }).expect_err("refused");
    assert_eq!(error, BLOCKS_NEED_WINDOWS);
    assert!(arguments(&Policy { blocked: &blocked, ..scene.policy(Isolation::Offline) }).is_ok(), "offline reaches nothing anyway");
}

#[test]
fn the_folder_of_the_private_homes_is_kept_out_wherever_it_is() {
    let scene = Scene::new();
    let homes = scene.root.join("disk").join("sandboxes");
    fs::create_dir_all(homes.join("shared")).expect("homes");
    let settings = [scene.settings.clone(), homes.clone()];
    for project in [homes.as_path(), &homes.join("shared"), &scene.root.join("disk")] {
        let error = check_project_folder(project, &scene.home, &settings).expect_err("refused");
        assert!(error.contains("where rustyshell keeps its settings"), "{error}");
    }
    assert!(check_read_only_path(&homes, &scene.home, &settings).is_err());
    assert!(check_project_folder(&scene.project, &scene.home, &settings).is_ok());
}

#[test]
fn a_home_behind_a_link_is_still_recognized() {
    let scene = Scene::new();
    let link = scene.root.join("home-link");
    std::os::unix::fs::symlink(&scene.home, &link).expect("link");
    let config = scene.home.join(".config");
    fs::create_dir_all(&config).expect("config");
    assert!(check_project_folder(&config, &link, &[link.join(".config").join("rustyshell")]).is_err());
    assert!(check_project_folder(&scene.home, &link, std::slice::from_ref(&scene.settings)).is_err());
}

#[cfg(unix)]
#[test]
fn the_login_shell_comes_from_passwd() {
    let passwd = "root:x:0:0::/root:/bin/bash\nuser:x:1000:1000::/home/user:/bin/fish\n";
    assert_eq!(shell_in_passwd(passwd, 1000).as_deref(), Some("/bin/fish"));
    assert_eq!(shell_in_passwd(passwd, 1), None);
}

#[test]
fn an_existing_startup_file_is_kept() {
    let scene = Scene::new();
    let file = scene.private_home.join(".zshrc");
    fs::write(&file, "mine").expect("file");
    prepare_private_home(&scene.private_home).expect("prepare");
    assert_eq!(fs::read_to_string(file).expect("file"), "mine");
}

#[test]
fn a_saved_workspace_without_a_level_stays_open() {
    assert_eq!(Isolation::default(), Isolation::Full);
    assert_eq!(serde_json::to_string(&Isolation::Offline).expect("json"), "\"offline\"");
}

#[test]
fn names_from_earlier_versions_still_load() {
    let read = |text: &str| serde_json::from_str::<Isolation>(text).expect("json");
    assert_eq!(read("\"open\""), Isolation::Full);
    assert_eq!(read("\"box\""), Isolation::Sandbox);
    assert_eq!(read("\"sealed\""), Isolation::Offline);
}

#[test]
fn new_workspaces_start_as_safe_as_the_system_allows() {
    assert_eq!(Isolation::for_new_workspace(), if cfg!(unix) { Isolation::Sandbox } else { Isolation::Full });
}

mod terminal {
    use std::time::{Duration, Instant};

    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    use iced::futures::channel::mpsc::unbounded;

    use super::*;
    use crate::terminal::{GridSize, Terminal};

    fn screen(terminal: &Terminal) -> String {
        terminal.with_term(|term| {
            let grid = term.grid();
            let mut text = String::new();
            for line in 0..grid.screen_lines() as i32 {
                for column in 0..grid.columns() {
                    text.push(grid[Line(line)][Column(column)].c);
                }
                text.push('\n');
            }
            text
        })
    }

    fn wait_for(terminal: &Terminal, expected: &str) -> String {
        let started = Instant::now();
        loop {
            let text = screen(terminal);
            if text.contains(expected) {
                return text;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "missing {expected:?} in:\n{text}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn sandboxed(scene: &Scene, script: &str) -> Terminal {
        let program = ("/bin/sh".to_owned(), vec!["-c".to_owned(), script.to_owned()]);
        let launch = Launch { program: Some(program), directory: None, env: Vec::new() };
        // Sealed needs no launcher, which only the real binary provides.
        let wrapped = wrap(launch, &scene.policy(Isolation::Offline)).expect("wrap");
        let (sender, receiver) = unbounded();
        std::mem::forget(receiver);
        Terminal::spawn(1, wrapped, sender).expect("spawn")
    }

    #[test]
    fn input_and_resize_work_through_the_sandbox() {
        let scene = Scene::new();
        let mut terminal = sandboxed(&scene, "read line; echo got:$line; sleep 0.3; stty size; sleep 5");
        terminal.resize(GridSize { columns: 100, lines: 30, cell_width: 8, cell_height: 16 });
        terminal.input(b"hello\r".to_vec());
        wait_for(&terminal, "got:hello");
        wait_for(&terminal, "30 100");
    }

    #[test]
    fn ctrl_c_stops_a_command_but_not_the_shell() {
        let scene = Scene::new();
        let terminal = sandboxed(&scene, "exec bash --norc --noprofile -i");
        terminal.input(b"PS1='prompt> '\r".to_vec());
        wait_for(&terminal, "prompt>");
        terminal.input(b"sleep 100; echo finished-$?\r".to_vec());
        std::thread::sleep(Duration::from_millis(300));
        terminal.input(vec![3]);
        std::thread::sleep(Duration::from_millis(300));
        terminal.input(b"echo still-$((40+2))\r".to_vec());
        wait_for(&terminal, "still-42");
    }

    #[test]
    fn zsh_starts_at_a_prompt_in_an_empty_home() {
        if !Path::new("/usr/bin/zsh").exists() {
            return;
        }
        let scene = Scene::new();
        let terminal = sandboxed(&scene, "exec zsh -i");
        std::thread::sleep(Duration::from_millis(500));
        terminal.input(b"echo typed-$((40+2))\r".to_vec());
        let screen = wait_for(&terminal, "typed-42");
        assert!(!screen.contains("zsh-newuser-install"), "{screen}");
    }

    #[test]
    fn closing_a_terminal_ends_everything_inside() {
        let scene = Scene::new();
        let marker = scene.project.join("still-running");
        let script = format!("echo started; (sleep 2; touch '{}') & sleep 100", marker.display());
        let terminal = sandboxed(&scene, &script);
        wait_for(&terminal, "started");
        drop(terminal);
        std::thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "a process outlived its sandbox");
    }

    #[test]
    fn a_terminal_runs_inside_the_sandbox() {
        let scene = Scene::new();
        let terminal = sandboxed(&scene, "echo sandbox-$(hostname 2>/dev/null || cat /proc/sys/kernel/hostname); sleep 5");
        wait_for(&terminal, "sandbox-sandbox");
    }
}

#[test]
fn a_link_folder_is_shown_read_only_and_its_variable_survives_the_cleared_environment() {
    let scene = Scene::new();
    let folder = scene.root.join("link");
    let command = scene.root.join("rustyshell");
    let mount = LinkMount { folder: &folder, command: &command };
    let arguments = arguments(&Policy { link: Some(mount), ..scene.policy(Isolation::Sandbox) }).expect("arguments");
    let joined = arguments.join(" ");
    assert!(joined.contains(&format!("--ro-bind {} {}", folder.display(), crate::link::SANDBOX_FOLDER)), "{joined}");
    assert!(joined.contains(&format!("--ro-bind {} {}/rustyshell-link", command.display(), crate::link::SANDBOX_BIN)));
    assert!(joined.contains(&format!("--ro-bind {} {}/rustyshell-usage", command.display(), crate::link::SANDBOX_BIN)));
    let cleared = arguments.iter().position(|argument| argument == "--clearenv").expect("clearenv");
    let variable = arguments.iter().position(|argument| argument == crate::link::SOCKET_VARIABLE).expect("variable");
    assert!(variable > cleared, "set after the environment is cleared");
    let unlinked = arguments_without_link(&scene);
    assert!(!unlinked.contains("/run/rustyshell"), "no link, nothing mounted");
}

#[test]
fn a_sandbox_writes_its_usage_and_nothing_else_in_its_link_folder() {
    let scene = Scene::new();
    let folder = scene.root.join("link");
    fs::create_dir_all(folder.join(crate::usage::FOLDER)).expect("folder");
    let command = scene.root.join("rustyshell");
    fs::write(&command, "#!/bin/sh\n").expect("command");
    fs::set_permissions(&command, std::os::unix::fs::PermissionsExt::from_mode(0o755)).expect("mode");
    let mount = LinkMount { folder: &folder, command: &command };
    let arguments = arguments(&Policy { link: Some(mount), ..scene.policy(Isolation::Sandbox) }).expect("arguments");
    let script = "command -v rustyshell-usage >/dev/null || echo missing; echo numbers > \"$RUSTYSHELL_USAGE\"; touch /run/rustyshell/planted 2>/dev/null || echo denied";
    let output = Command::new("bwrap").args(arguments).args(["--", "/bin/sh", "-c", script]).output().expect("bwrap runs");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "denied", "{}", String::from_utf8_lossy(&output.stderr));
    let written = folder.join(crate::usage::FOLDER).join(crate::usage::FILE);
    assert_eq!(fs::read_to_string(written).expect("file"), "numbers\n");
    assert!(!folder.join("planted").exists());
}

fn arguments_without_link(scene: &Scene) -> String {
    arguments(&scene.policy(Isolation::Sandbox)).expect("arguments").join(" ")
}

#[test]
fn a_write_beside_the_project_fails_instead_of_making_a_copy() {
    let scene = Scene::new();
    let work = scene.home.join("work");
    let tried = format!(
        "mkdir ../copy 2>/dev/null && echo written || echo denied; echo x > '{}/note' 2>/dev/null && echo written || echo denied; ls '{}'",
        work.display(),
        work.display()
    );
    assert_eq!(scene.run(&tried), "denied\ndenied\nproject", "the parent shows only the project");
    scene.run("mkdir -p sub && echo ok > sub/file");
    assert_eq!(fs::read_to_string(scene.project.join("sub/file")).expect("file"), "ok\n");
    let written: Vec<_> = walk(&scene.private_home).into_iter().filter(|path| path.is_file()).collect();
    assert!(written.is_empty(), "nothing lands in the private home: {written:?}");
    // The home itself stays the sandbox's to write.
    assert_eq!(scene.run("echo x > \"$HOME/note\" && echo written"), "written");
}

fn walk(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().flat_map(|entry| std::iter::once(entry.path()).chain(walk(&entry.path()))).collect()
}

#[test]
fn every_path_to_the_project_leads_into_it() {
    let scene = Scene::new();
    // The project chosen through a link, and a home that `$HOME` names through one.
    std::os::unix::fs::symlink(scene.home.join("work"), scene.home.join("linked")).expect("link");
    let chosen = scene.home.join("linked").join("project");
    let home = scene.root.join("home-link");
    std::os::unix::fs::symlink(&scene.home, &home).expect("link");
    let policy = Policy { project: &chosen, real_home: &home, ..scene.policy(Isolation::Sandbox) };
    let script = format!(
        "pwd; echo a > '{}/a'; echo b > '{}/b'; echo c > \"$HOME/work/project/c\"; echo d > \"$HOME/linked/project/d\"",
        scene.project.display(),
        chosen.display()
    );
    let output = Command::new("bwrap").args(arguments(&policy).expect("arguments")).args(["--", "/bin/sh", "-c", &script]).output().expect("bwrap runs");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), chosen.display().to_string(), "it starts where it was chosen");
    for name in ["a", "b", "c", "d"] {
        assert!(scene.project.join(name).is_file(), "{name} reached the project");
    }
}

#[test]
fn the_layer_covers_the_parents_the_sandbox_makes() {
    let home = Path::new("/home/me");
    let layer = |path: &str| paths::layer(Path::new(path), home);
    assert_eq!(layer("/home/me/folder/workspace"), Some(PathBuf::from("/home/me/folder")));
    assert_eq!(layer("/home/me/a/b/workspace"), Some(PathBuf::from("/home/me/a")));
    assert_eq!(layer("/home/me/workspace"), None, "the home stays writable");
    assert_eq!(layer("/home/me/go/src/x/workspace"), Some(PathBuf::from("/home/me/go/src")), "Go keeps its cache");
    assert_eq!(layer("/home/me/go/workspace"), None);
    assert_eq!(layer("/home/me/.cache/workspace"), None);
    assert_eq!(layer("/data/folder/workspace"), Some(PathBuf::from("/data")));
    assert_eq!(layer("/var/home/me/workspace"), Some(PathBuf::from("/var/home")));
    assert_eq!(layer("/tmp/workspace"), None);
    assert_eq!(layer("/opt/x/workspace"), None, "the system's folders are read-only already");
    let spellings = [PathBuf::from("/home/me/a/b/workspace"), PathBuf::from("/home/me/a/workspace"), PathBuf::from("/data/workspace")];
    assert_eq!(paths::layers(&spellings, home), [PathBuf::from("/data"), PathBuf::from("/home/me/a")], "one layer covers what is below it");
}
