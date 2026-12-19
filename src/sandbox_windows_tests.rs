use std::path::{Path, PathBuf};

use super::{Plan, plan, quote};
use crate::environment::Variable;
use crate::network_rules::Block;
use crate::sandbox::{Isolation, Policy};

#[test]
fn quotes_arguments_as_the_c_runtime_reads_them() {
    assert_eq!(quote("pwsh.exe"), "pwsh.exe");
    assert_eq!(quote(""), "\"\"");
    assert_eq!(quote("C:\\Program Files\\Git\\bin\\bash.exe"), "\"C:\\Program Files\\Git\\bin\\bash.exe\"");
    assert_eq!(quote("say \"hi\""), "\"say \\\"hi\\\"\"");
    // Backslashes count only before a quote, including the closing one.
    assert_eq!(quote("C:\\a b\\"), "\"C:\\a b\\\\\"");
    assert_eq!(quote("a\\\\\"b c"), "\"a\\\\\\\\\\\"b c\"");
    assert_eq!(quote("C:\\plain\\path"), "C:\\plain\\path");
}

/// Folders standing in for a user's home and settings, made new for each test.
struct Scene {
    root: PathBuf,
}

impl Scene {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("rustyshell-windows-sandbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["home/project", "settings/sandboxes/1/home", "shared"] {
            std::fs::create_dir_all(root.join(folder)).expect("scene folders");
        }
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn plan(&self, isolation: Isolation, env: &[(String, String)]) -> Result<Plan, String> {
        self.plan_with(isolation, env, &[])
    }

    fn plan_with(&self, isolation: Isolation, env: &[(String, String)], variables: &[Variable]) -> Result<Plan, String> {
        self.plan_blocking(isolation, env, variables, &[])
    }

    fn plan_blocking(&self, isolation: Isolation, env: &[(String, String)], variables: &[Variable], blocked: &[Block]) -> Result<Plan, String> {
        let (project, home, private_home, settings) =
            (self.path("home/project"), self.path("home"), self.path("settings/sandboxes/1/home"), self.path("settings"));
        let writable = [self.path("shared")];
        let policy = Policy {
            isolation,
            project: &project,
            real_home: &home,
            private_home: &private_home,
            settings: std::slice::from_ref(&settings),
            read_only: &[],
            writable: &writable,
            docker: None,
            env,
            variables,
            blocked,
            local_network: false,
            localhost: false,
            link: None,
        };
        plan(&policy, "C:\\Program Files\\PowerShell\\7\\pwsh.exe", &["-NoLogo".to_owned()], &[])
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn value<'a>(plan: &'a Plan, name: &str) -> Option<&'a str> {
    plan.env.iter().find(|(other, _)| other == name).map(|(_, value)| value.as_str())
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn the_sandbox_writes_only_to_its_project_home_and_shared_folders() {
    let scene = Scene::new("writable");
    let plan = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    let expected = [text(&scene.path("home/project")), text(&scene.path("settings/sandboxes/1/home")), text(&scene.path("shared"))];
    assert_eq!(plan.writable, expected);
    assert_eq!(plan.directory, text(&scene.path("home/project")));
    assert_eq!(value(&plan, "RUSTYSHELL_SANDBOX_COMMAND"), Some("\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo"));
    assert!(plan.network);
}

#[test]
fn the_folders_windows_replaces_are_put_back() {
    let scene = Scene::new("replaced");
    let plan = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    for name in ["LOCALAPPDATA", "TEMP", "TMP"] {
        let copy = format!("RUSTYSHELL_SANDBOX_KEEP_{name}");
        assert_eq!(value(&plan, &copy), value(&plan, name), "{name}");
        assert!(plan.command_line.contains(&format!("set \"{name}=!{copy}!\"&set \"{copy}=\"&")), "{}", plan.command_line);
    }
    let start = "set \"RUSTYSHELL_SANDBOX_LOCK=nul\"&(if /i \"!LOCALAPPDATA:~-3!\"==\"\\AC\" mkdir \"!LOCALAPPDATA!\" >nul 2>nul&set \"RUSTYSHELL_SANDBOX_LOCK=!LOCALAPPDATA!\\..\\running\")";
    let restore = "set \"LOCALAPPDATA=!RUSTYSHELL_SANDBOX_KEEP_LOCALAPPDATA!\"&set \"RUSTYSHELL_SANDBOX_KEEP_LOCALAPPDATA=\"&set \"TEMP=!RUSTYSHELL_SANDBOX_KEEP_TEMP!\"&set \"RUSTYSHELL_SANDBOX_KEEP_TEMP=\"&set \"TMP=!RUSTYSHELL_SANDBOX_KEEP_TMP!\"&set \"RUSTYSHELL_SANDBOX_KEEP_TMP=\"";
    let run = "(set \"RUSTYSHELL_SANDBOX_LOCK=\"&!RUSTYSHELL_SANDBOX_COMMAND!) 9>\"!RUSTYSHELL_SANDBOX_LOCK!\"";
    assert!(plan.command_line.ends_with(&format!(" /d /v:on /s /c \"{start}&{restore}&{run}\"")), "{}", plan.command_line);
    let elsewhere = [("LOCALAPPDATA".to_owned(), "D:\\local".to_owned())];
    let plan = scene.plan(Isolation::Sandbox, &elsewhere).expect("plan");
    assert_eq!(value(&plan, "RUSTYSHELL_SANDBOX_KEEP_LOCALAPPDATA"), Some("D:\\local"), "the workspace's own");
}

#[test]
fn the_documents_folder_is_in_place() {
    let scene = Scene::new("documents");
    scene.plan(Isolation::Sandbox, &[]).expect("plan");
    assert!(scene.path("settings/sandboxes/1/home").join("Documents").is_dir());
}

#[test]
fn folders_of_ended_containers_are_removed() {
    let scene = Scene::new("stale");
    let packages = scene.path("settings/sandboxes/1/home").join("AppData\\Local").join("Packages");
    let ended = packages.join("sandbox.{1111}");
    let half = packages.join("sandbox.{2222}.stale");
    let other = packages.join("Vendor.App");
    for folder in [ended.join("AC"), half.join("AC"), other.clone()] {
        std::fs::create_dir_all(folder).expect("folder");
    }
    scene.plan(Isolation::Sandbox, &[]).expect("plan");
    assert!(!ended.exists() && !half.exists(), "ended containers stay");
    assert!(other.is_dir(), "only containers' folders go");
    let elsewhere = scene.path("elsewhere").join("Packages").join("sandbox.{3333}");
    std::fs::create_dir_all(&elsewhere).expect("folder");
    let local = [("LOCALAPPDATA".to_owned(), text(&scene.path("elsewhere")))];
    scene.plan(Isolation::Sandbox, &local).expect("plan");
    assert!(elsewhere.is_dir(), "a folder outside the private home is not this program's");
}

#[test]
fn installed_tools_of_the_private_home_come_first_on_the_path() {
    let scene = Scene::new("installed");
    let home = scene.path("settings/sandboxes/1/home");
    let plain = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    for folder in ["AppData\\Roaming\\npm", ".local\\bin"] {
        std::fs::create_dir_all(home.join(folder)).expect("folder");
    }
    let plan = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    let expected = format!("{};{};{}", text(&home.join(".local\\bin")), text(&home.join("AppData\\Roaming\\npm")), value(&plain, "PATH").expect("PATH"));
    assert_eq!(value(&plan, "PATH"), Some(expected.as_str()), "only the folders that exist");
}

#[test]
fn the_home_inside_is_the_private_one() {
    let scene = Scene::new("home");
    let plan = scene.plan(Isolation::Offline, &[]).expect("plan");
    let home = text(&scene.path("settings/sandboxes/1/home"));
    for name in ["HOME", "USERPROFILE"] {
        assert_eq!(value(&plan, name), Some(home.as_str()), "{name}");
    }
    assert_eq!(value(&plan, "PI_CODING_AGENT_DIR"), Some(format!("{home}\\.pi\\agent").as_str()));
    for name in ["APPDATA", "LOCALAPPDATA", "TEMP", "TMP"] {
        assert!(value(&plan, name).is_some_and(|folder| folder.starts_with(&home)), "{name}");
        assert!(Path::new(value(&plan, name).unwrap_or_default()).is_dir(), "{name} exists");
    }
    assert!(!plan.network);
}

#[test]
fn nothing_of_the_application_environment_crosses_over() {
    let scene = Scene::new("environment");
    let plan = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    let made = ["PATH", "HOME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "PI_CODING_AGENT_DIR", "TERM", "COLORTERM"];
    for (name, _) in &plan.env {
        let own = name.starts_with("RUSTYSHELL_SANDBOX_");
        assert!(own || made.contains(&name.as_str()) || super::SYSTEM_VARIABLES.contains(&name.as_str()), "{name} crossed over");
    }
}

#[test]
fn the_workspace_variables_win() {
    let scene = Scene::new("workspace");
    let env = [("home".to_owned(), "elsewhere".to_owned()), ("TOKEN".to_owned(), "secret".to_owned())];
    let plan = scene.plan(Isolation::Sandbox, &env).expect("plan");
    assert_eq!(value(&plan, "home"), Some("elsewhere"));
    assert_eq!(value(&plan, "HOME"), None, "names differ only in case on Windows");
    assert_eq!(value(&plan, "TOKEN"), Some("secret"));
}

#[test]
fn a_workspace_variable_extends_what_the_sandbox_makes() {
    let scene = Scene::new("extended");
    let variables = [r"Path=$PATH;C:\tools", r"TOOLS=$USERPROFILE\tools"].map(|input| Variable::parse(input).expect("variable"));
    let plain = scene.plan(Isolation::Sandbox, &[]).expect("plan");
    let plan = scene.plan_with(Isolation::Sandbox, &[], &variables).expect("plan");
    let made = value(&plain, "PATH").expect("PATH");
    assert_eq!(value(&plan, "Path"), Some(format!(r"{made};C:\tools").as_str()));
    assert_eq!(value(&plan, "PATH"), None, "one variable, named as the workspace names it");
    let home = text(&scene.path("settings/sandboxes/1/home"));
    assert_eq!(value(&plan, "TOOLS"), Some(format!(r"{home}\tools").as_str()), "the home inside, not the real one");
}

#[test]
fn only_a_sandbox_with_network_carries_blocked_addresses() {
    let scene = Scene::new("blocked");
    let blocked = [Block::parse("203.0.113.0/24 tcp:443").expect("block")];
    let plan = scene.plan_blocking(Isolation::Sandbox, &[], &[], &blocked).expect("plan");
    assert_eq!(plan.blocked, blocked);
    let carried: Plan = serde_json::from_str(&serde_json::to_string(&plan).expect("json")).expect("json");
    assert_eq!(carried.blocked, blocked, "the launcher reads the same");
    let offline = scene.plan_blocking(Isolation::Offline, &[], &[], &blocked).expect("plan");
    assert!(offline.blocked.is_empty(), "offline reaches nothing anyway");
    assert!(!plan.local_network, "closed unless chosen");
    assert!(!plan.localhost, "closed unless chosen");
}

#[test]
fn a_project_holding_the_home_is_refused() {
    let scene = Scene::new("refused");
    let (project, home, private_home, settings) = (scene.path(""), scene.path("home"), scene.path("settings/sandboxes/1/home"), scene.path("settings"));
    let policy = Policy {
        isolation: Isolation::Sandbox,
        project: &project,
        real_home: &home,
        private_home: &private_home,
        settings: std::slice::from_ref(&settings),
        read_only: &[],
        writable: &[],
        docker: None,
        env: &[],
        variables: &[],
        blocked: &[],
        local_network: false,
        localhost: false,
        link: None,
    };
    assert!(plan(&policy, "cmd.exe", &[], &[]).is_err());
}

/// These attack a real process container, so they run only where Windows has one.
#[cfg(windows)]
mod contained {
    use std::path::PathBuf;

    use super::super::{available, plan, request};
    use crate::sandbox::{Isolation, Policy};

    /// A project, a secret beside it and a sandbox's settings, all in the real profile, which
    /// is what a sandbox must not see.
    struct Scene {
        root: PathBuf,
        home: PathBuf,
    }

    impl Scene {
        fn new(name: &str) -> Option<Self> {
            if !available() {
                eprintln!("skipped: this Windows has no MXC process containers");
                return None;
            }
            let home = crate::sandbox::real_home().expect("USERPROFILE");
            let root = home.join(format!("rustyshell-mxc-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for folder in ["project", "settings\\sandboxes\\1\\home"] {
                std::fs::create_dir_all(root.join(folder)).expect("scene folders");
            }
            std::fs::write(root.join("secret.txt"), "secret").expect("secret");
            std::fs::write(root.join("project\\notes.txt"), "notes").expect("notes");
            Some(Self { root, home })
        }

        /// Runs `command` with `cmd.exe` in the sandbox. It is quoted for programs that read
        /// their command line as the C runtime does, which `cmd.exe` does not, so it holds no
        /// quotes; the scene's paths hold no spaces. and returns its exit code and output.
        fn run(&self, isolation: Isolation, command: &str) -> (i32, String) {
            self.run_blocking(isolation, command, &[])
        }

        fn run_blocking(&self, isolation: Isolation, command: &str, blocked: &[&str]) -> (i32, String) {
            self.run_with(isolation, command, blocked, false)
        }

        fn run_with(&self, isolation: Isolation, command: &str, blocked: &[&str], local_network: bool) -> (i32, String) {
            self.run_open(isolation, command, blocked, local_network, false)
        }

        fn run_open(&self, isolation: Isolation, command: &str, blocked: &[&str], local_network: bool, localhost: bool) -> (i32, String) {
            self.run_program(isolation, "cmd.exe", &["/d".to_owned(), "/c".to_owned(), command.to_owned()], blocked, local_network, localhost)
        }

        fn run_program(&self, isolation: Isolation, program: &str, arguments: &[String], blocked: &[&str], local_network: bool, localhost: bool) -> (i32, String) {
            let blocked: Vec<crate::network_rules::Block> = blocked.iter().map(|block| crate::network_rules::Block::parse(block).expect("block")).collect();
            let (project, private_home, settings) = (self.root.join("project"), self.root.join("settings\\sandboxes\\1\\home"), self.root.join("settings"));
            let policy = Policy {
                isolation,
                project: &project,
                real_home: &self.home,
                private_home: &private_home,
                settings: std::slice::from_ref(&settings),
                read_only: &[],
                writable: &[],
                docker: None,
                env: &[],
                variables: &[],
                blocked: &blocked,
                local_network,
                localhost,
                link: None,
            };
            let plan = plan(&policy, program, arguments, &[]).expect("plan");
            let output = mxc_sdk::v1::run(request(plan), Default::default()).expect("the sandbox starts");
            let code = match output.outcome {
                mxc_sdk::v1::WaitResult::Exited(code) => code,
                other => panic!("{other:?}"),
            };
            let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            (code, text)
        }
    }

    impl Drop for Scene {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_project_is_read_and_written() {
        let Some(scene) = Scene::new("project") else { return };
        let (code, output) = scene.run(Isolation::Sandbox, "type notes.txt && echo made> made.txt");
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("notes"), "{output}");
        assert!(scene.root.join("project\\made.txt").is_file());
    }

    #[test]
    fn the_profile_beside_the_project_is_closed() {
        let Some(scene) = Scene::new("profile") else { return };
        let secret = scene.root.join("secret.txt");
        let (code, output) = scene.run(Isolation::Sandbox, &format!("type {}", secret.display()));
        assert_ne!(code, 0, "{output}");
        assert!(!output.contains("secret"), "{output}");
        let escape = scene.root.join("escape.txt");
        let (code, output) = scene.run(Isolation::Sandbox, &format!("echo out> {}", escape.display()));
        assert_ne!(code, 0, "{output}");
        assert!(!escape.exists());
        let desktop = scene.home.join("Desktop");
        let (code, output) = scene.run(Isolation::Sandbox, &format!("dir {}", desktop.display()));
        assert_ne!(code, 0, "{output}");
    }

    #[test]
    fn the_home_inside_is_the_private_one() {
        let Some(scene) = Scene::new("home") else { return };
        let (code, output) = scene.run(Isolation::Sandbox, "echo %USERPROFILE%& echo kept> %USERPROFILE%\\kept.txt");
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("settings\\sandboxes\\1\\home"), "{output}");
        assert!(scene.root.join("settings\\sandboxes\\1\\home\\kept.txt").is_file());
    }

    #[test]
    fn the_local_folders_stay_in_the_private_home() {
        let Some(scene) = Scene::new("local") else { return };
        // A program the shell starts sees them as the shell does.
        let (code, output) = scene.run(Isolation::Sandbox, "cmd /d /c set LOCALAPPDATA& cmd /d /c set TEMP& cmd /d /c set TMP& cmd /d /c set RUSTYSHELL_SANDBOX_KEEP");
        assert_ne!(code, 0, "the copies are gone: {output}");
        let home = scene.root.join("settings\\sandboxes\\1\\home");
        assert!(output.contains(&format!("LOCALAPPDATA={}\\AppData\\Local\r\n", home.display())), "{output}");
        assert!(output.contains(&format!("TEMP={}\\AppData\\Local\\Temp\r\n", home.display())), "{output}");
        assert!(output.contains(&format!("TMP={}\\AppData\\Local\\Temp\r\n", home.display())), "{output}");
    }

    #[test]
    fn the_container_folder_is_made_and_kept_while_it_runs() {
        let Some(scene) = Scene::new("container") else { return };
        let packages = scene.root.join("settings\\sandboxes\\1\\home\\AppData\\Local\\Packages");
        let check = format!("for /d %d in ({}\\sandbox.*) do @if exist %d\\AC\\ if exist %d\\running echo live", packages.display());
        let (code, output) = scene.run(Isolation::Sandbox, &check);
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("live"), "{output}");
        // The next start removes it, the container having ended.
        scene.run(Isolation::Sandbox, "rem");
        let (_, output) = scene.run(Isolation::Sandbox, &format!("dir /b /ad {}", packages.display()));
        assert_eq!(output.lines().filter(|line| line.starts_with("sandbox.")).count(), 1, "{output}");
    }

    #[test]
    fn a_running_container_folder_is_not_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let Some(scene) = Scene::new("running") else { return };
        let live = scene.root.join("settings\\sandboxes\\1\\home\\AppData\\Local\\Packages\\sandbox.{4444}");
        std::fs::create_dir_all(live.join("AC")).expect("folder");
        let _open = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(live.join("running")).expect("lock");
        let (code, output) = scene.run(Isolation::Sandbox, "rem");
        assert_eq!(code, 0, "{output}");
        assert!(live.join("AC").is_dir(), "a running container lost its folder");
    }

    #[test]
    fn the_exit_code_is_the_program_s() {
        let Some(scene) = Scene::new("exit") else { return };
        let (code, output) = scene.run(Isolation::Sandbox, "exit 7");
        assert_eq!(code, 7, "{output}");
    }

    #[test]
    fn arguments_reach_the_program_as_written() {
        let Some(scene) = Scene::new("arguments") else { return };
        let (code, output) = scene.run(Isolation::Sandbox, "echo a ^& b ^^ !x!");
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("a & b ^ !x!"), "{output}");
    }

    #[test]
    fn a_program_named_by_its_path_gets_its_arguments() {
        let Some(scene) = Scene::new("path") else { return };
        let system = std::env::var("SystemRoot").expect("SystemRoot");
        let arguments = ["/d".to_owned(), "/c".to_owned(), "echo reached".to_owned()];
        let (code, output) = scene.run_program(Isolation::Sandbox, &format!("{system}\\System32\\cmd.exe"), &arguments, &[], false, false);
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("reached"), "{output}");
    }

    #[test]
    fn the_test_environment_does_not_cross_over() {
        let Some(scene) = Scene::new("environment") else { return };
        // Cargo sets these for every test it runs.
        assert!(std::env::var("CARGO_PKG_NAME").is_ok());
        let (code, output) = scene.run(Isolation::Sandbox, "set");
        assert_eq!(code, 0, "{output}");
        assert!(!output.contains("CARGO_PKG_NAME"), "{output}");
    }

    #[test]
    fn offline_has_no_network() {
        let Some(scene) = Scene::new("offline") else { return };
        let fetch = "curl.exe -s -m 10 -o NUL http://example.com";
        let (code, output) = scene.run(Isolation::Sandbox, fetch);
        assert_eq!(code, 0, "the sandbox reaches the network: {output}");
        let (code, output) = scene.run(Isolation::Offline, fetch);
        assert_ne!(code, 0, "offline reached the network: {output}");
    }

    /// Exit code 0 when the address answers over HTTP, as curl tells it.
    fn fetch(url: &str) -> String {
        format!("curl.exe -k -s -m 10 -o NUL {url}")
    }

    #[test]
    fn a_blocked_address_is_out_of_reach_and_the_rest_is_not() {
        let Some(scene) = Scene::new("blocked") else { return };
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("http://1.1.1.1"), &["1.1.1.1"]);
        assert_ne!(code, 0, "reached a blocked address: {output}");
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("http://1.0.0.1"), &["1.1.1.1"]);
        assert_eq!(code, 0, "lost an address beside it: {output}");
    }

    #[test]
    fn ports_are_blocked_on_their_own_or_with_an_address() {
        let Some(scene) = Scene::new("ports") else { return };
        let blocked = ["1.0.0.0/24 tcp:443", "udp:9"];
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("https://1.0.0.1"), &blocked);
        assert_ne!(code, 0, "reached a blocked port: {output}");
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("http://1.0.0.1"), &blocked);
        assert_eq!(code, 0, "lost another port of the address: {output}");
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("https://1.1.1.1"), &blocked);
        assert_eq!(code, 0, "lost the port elsewhere: {output}");
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("http://1.1.1.1"), &["tcp"]);
        assert_ne!(code, 0, "a protocol alone blocks all of it: {output}");
        let (code, output) = scene.run_blocking(Isolation::Sandbox, &fetch("http://1.1.1.1"), &["tcp:80-81"]);
        assert_ne!(code, 0, "a range holds its ends: {output}");
    }

    #[test]
    fn the_local_network_is_closed() {
        let Some(scene) = Scene::new("local") else { return };
        // The gateway of the machine, which answers outside.
        let Some(gateway) = default_gateway() else {
            eprintln!("skipped: no default gateway");
            return;
        };
        let local = fetch(&format!("http://{gateway}"));
        let (code, output) = scene.run(Isolation::Sandbox, &local);
        assert_ne!(code, 0, "reached the local network: {output}");
        let (code, output) = scene.run_with(Isolation::Sandbox, &local, &[], true);
        assert_eq!(code, 0, "the local network stayed closed when let in: {output}");
        let (code, output) = scene.run_with(Isolation::Sandbox, &local, &[gateway.as_str()], true);
        assert_ne!(code, 0, "a blocked address of the local network was reached: {output}");
        let (code, output) = scene.run_with(Isolation::Offline, &local, &[], true);
        assert_ne!(code, 0, "offline reached the local network: {output}");
    }

    /// A server on the loopback address of the computer, which answers each connection once.
    fn loopback_server() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let address = listener.local_addr().expect("address");
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                // A connection closed with its request unread is reset before the answer arrives.
                let _ = stream.read(&mut [0; 1024]);
                let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\npong");
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });
        format!("curl.exe -s -m 5 http://{address}/")
    }

    #[test]
    fn localhost_is_closed_unless_let_in() {
        let Some(scene) = Scene::new("localhost") else { return };
        let fetch = loopback_server();
        let (code, output) = scene.run(Isolation::Sandbox, &fetch);
        assert_ne!(code, 0, "reached localhost: {output}");
        let (code, output) = scene.run_open(Isolation::Sandbox, &fetch, &[], true, false);
        assert_ne!(code, 0, "the local network opened localhost: {output}");
        let (code, output) = scene.run_open(Isolation::Sandbox, &fetch, &[], false, true);
        assert_eq!(code, 0, "localhost stayed closed when let in: {output}");
        assert!(output.contains("pong"), "{output}");
        let (code, output) = scene.run_open(Isolation::Offline, &fetch, &[], false, true);
        assert_ne!(code, 0, "offline reached localhost: {output}");
    }

    fn default_gateway() -> Option<String> {
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "(Get-NetRoute -DestinationPrefix 0.0.0.0/0 | Sort-Object RouteMetric | Select-Object -First 1).NextHop"])
            .output()
            .ok()?;
        let gateway = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (!gateway.is_empty() && gateway != "0.0.0.0").then_some(gateway)
    }
}
