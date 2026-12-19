//! These tests attack the proxy as a sandbox would, against a daemon that only remembers.

use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::http::{self, Framing};
use super::proxy::{DaemonSocket, Proxy};
use super::rules::{Daemon, LABEL, Scope, inspects_body, review};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn temporary() -> PathBuf {
    let unique = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("rusty-docker-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    std::fs::canonicalize(folder).expect("resolved")
}

/// Containers, volumes and networks by name, each with the workspace label it wears.
#[derive(Default)]
struct FakeDaemon {
    things: HashMap<String, Value>,
    calls: Mutex<Vec<(String, String, Option<String>)>>,
}

impl FakeDaemon {
    fn with(mut self, path: &str, value: Value) -> Self {
        self.things.insert(path.to_owned(), value);
        self
    }

    fn container(self, name: &str, id: &str, label: Option<&str>) -> Self {
        let labels = label.map_or(json!({}), |label| json!({ LABEL: label }));
        self.with(&format!("/containers/{name}/json"), json!({ "Id": id, "Config": { "Labels": labels } }))
    }

    fn volume(self, name: &str, label: Option<&str>) -> Self {
        let labels = label.map_or(json!(null), |label| json!({ LABEL: label }));
        self.with(&format!("/volumes/{name}"), json!({ "Name": name, "Labels": labels }))
    }
}

impl Daemon for FakeDaemon {
    fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String> {
        let body_text = body.map(|body| String::from_utf8_lossy(body).into_owned());
        self.calls.lock().expect("calls").push((method.to_owned(), path.to_owned(), body_text));
        match (method, self.things.get(path)) {
            ("GET", Some(value)) => Ok((200, value.to_string().into_bytes())),
            ("GET", None) => Ok((404, b"{\"message\":\"not found\"}".to_vec())),
            _ => Ok((201, b"{}".to_vec())),
        }
    }
}

struct Case {
    scope: Scope,
    project: PathBuf,
    daemon: FakeDaemon,
}

impl Case {
    fn new() -> Self {
        let project = temporary();
        Self { scope: Scope { workspace: 7, roots: vec![project.clone()] }, project, daemon: FakeDaemon::default() }
    }

    fn with(mut self, change: impl FnOnce(FakeDaemon) -> FakeDaemon) -> Self {
        self.daemon = change(self.daemon);
        self
    }

    fn send(&self, method: &str, target: &str, body: Option<Value>) -> Result<(String, Option<Value>), String> {
        let body = body.map(|body| body.to_string().into_bytes());
        review(method, target, body.as_deref(), &self.scope, &self.daemon)
            .map(|reviewed| (reviewed.target, reviewed.body.map(|body| serde_json::from_slice(&body).expect("json"))))
            .map_err(|refusal| refusal.message)
    }

    fn create(&self, host: Value) -> Result<Value, String> {
        self.send("POST", "/v1.47/containers/create?name=web", Some(json!({ "Image": "alpine", "HostConfig": host }))).map(|(_, body)| body.expect("body"))
    }

    fn project_text(&self) -> String {
        self.project.display().to_string()
    }
}

#[test]
fn everything_unlisted_is_refused() {
    let case = Case::new();
    for (method, target) in [
        ("POST", "/plugins/pull"),
        ("POST", "/v1.47/services/create"),
        ("POST", "/swarm/init"),
        ("GET", "/secrets"),
        ("POST", "/nodes/x/update"),
        ("GET", "/containers/json/"),
        ("GET", "/v1.47/containers/../plugins"),
        ("GET", "/containers%2Fjson"),
        ("GET", "//containers/json"),
        ("GET", "http://docker/containers/json"),
    ] {
        assert!(case.send(method, target, None).is_err(), "{method} {target}");
    }
    assert!(case.send("POST", "/build?networkmode=host", None).is_err());
    assert!(case.send("POST", "/build?networkmode=container:abc", None).is_err());
    assert!(case.send("POST", "/build?cgroupparent=%2F", None).is_err());
    assert!(case.send("POST", "/build?networkmode=bridge&t=web", None).is_ok());
    assert!(case.send("GET", "/v1.47/_ping", None).is_ok());
    assert!(case.send("POST", "/images/library/alpine:3/push", None).is_ok());
}

#[test]
fn a_container_mounts_only_whole_folders_of_the_workspace() {
    let case = Case::new();
    let inside = case.project.join("src");
    std::fs::create_dir_all(&inside).expect("folder");
    let link = case.project.join("to-root");
    std::os::unix::fs::symlink("/", &link).expect("link");
    let to_project = case.project.join("again");
    std::os::unix::fs::symlink(&case.project, &to_project).expect("link");

    let root = case.project_text();
    let body = case.create(json!({ "Binds": [format!("{root}:/app:ro")] })).expect("the project itself");
    assert_eq!(body["HostConfig"]["Binds"], json!([format!("{root}:/app:ro")]));
    let body = case.create(json!({ "Binds": [format!("{}:/app", to_project.display())] })).expect("a link to the project");
    assert_eq!(body["HostConfig"]["Binds"], json!([format!("{root}:/app")]), "the daemon gets the folder, not the link");

    for source in ["/", "/etc", &inside.display().to_string(), &link.display().to_string(), "/no/such/folder"] {
        assert!(case.create(json!({ "Binds": [format!("{source}:/host")] })).is_err(), "{source}");
        assert!(case.create(json!({ "Mounts": [{ "Type": "bind", "Source": source, "Target": "/host" }] })).is_err(), "{source}");
    }
    let body = case.create(json!({ "Mounts": [{ "Type": "bind", "Source": format!("{}/", root), "Target": "/app" }] })).expect("mount");
    assert_eq!(body["HostConfig"]["Mounts"][0]["Source"], json!(root));
    assert!(case.create(json!({ "Mounts": [{ "Type": "npipe", "Source": "x", "Target": "/x" }] })).is_err());
}

#[test]
fn field_names_are_read_as_the_daemon_reads_them() {
    let case = Case::new();
    assert!(case.create(json!({ "privileged": true })).is_err());
    assert!(case.create(json!({ "PRIVILEGED": true })).is_err());
    assert!(case.send("POST", "/containers/create", Some(json!({ "hostconfig": { "Privileged": true } }))).is_err());
    // Go folds the long s to s, so this is Binds.
    assert!(case.create(json!({ "Bindſ": ["/:/host"] })).is_err());
    let twice = br#"{"HostConfig":{"Privileged":false,"privileged":true}}"#;
    assert!(review("POST", "/containers/create", Some(twice), &case.scope, &case.daemon).is_err());
}

#[test]
fn a_container_gets_no_way_to_the_host() {
    let case = Case::new().with(|daemon| daemon.container("theirs", "abc", None));
    for host in [
        json!({ "Privileged": true }),
        json!({ "Devices": [{ "PathOnHost": "/dev/sda", "PathInContainer": "/dev/sda" }] }),
        json!({ "CapAdd": ["SYS_ADMIN"] }),
        json!({ "CapAdd": ["CAP_MKNOD"] }),
        json!({ "CapAdd": ["ALL"] }),
        json!({ "SecurityOpt": ["seccomp=unconfined"] }),
        json!({ "SecurityOpt": ["apparmor:unconfined"] }),
        json!({ "NetworkMode": "host" }),
        json!({ "PidMode": "host" }),
        json!({ "IpcMode": "host" }),
        json!({ "UTSMode": "host" }),
        json!({ "UsernsMode": "host" }),
        json!({ "CgroupnsMode": "host" }),
        json!({ "PidMode": "container:theirs" }),
        json!({ "VolumesFrom": ["theirs"] }),
        json!({ "Runtime": "kata" }),
        json!({ "CgroupParent": "/" }),
        json!({ "MaskedPaths": [] }),
        json!({ "VolumeDriver": "sshfs" }),
        json!({ "Mounts": [{ "Type": "volume", "Target": "/x", "VolumeOptions": { "DriverConfig": { "Name": "local", "Options": { "o": "bind", "device": "/" } } } }] }),
    ] {
        assert!(case.create(host.clone()).is_err(), "{host}");
    }
    let body = case.create(json!({ "CapAdd": ["NET_ADMIN"], "SecurityOpt": ["no-new-privileges:true"] })).expect("allowed");
    assert_eq!(body["HostConfig"]["CapDrop"], json!(["MKNOD"]), "no device files for the sandbox to open");
}

#[test]
fn what_is_made_wears_the_workspace_label() {
    let case = Case::new();
    let body = case.send("POST", "/containers/create", Some(json!({ "Image": "a", "Labels": { LABEL: "1", "app": "web" } }))).expect("create").1.expect("body");
    assert_eq!(body["Labels"], json!({ LABEL: "7", "app": "web" }));
    let body = case.send("POST", "/volumes/create", Some(json!({ "Name": "data" }))).expect("volume").1.expect("body");
    assert_eq!(body["Labels"][LABEL], json!("7"));
    let body = case.send("POST", "/networks/create", Some(json!({ "Name": "net" }))).expect("network").1.expect("body");
    assert_eq!(body["Labels"][LABEL], json!("7"));
    assert!(case.send("POST", "/volumes/create", Some(json!({ "Name": "d", "DriverOpts": { "device": "/" } }))).is_err());
}

#[test]
fn only_the_workspace_containers_can_be_reached() {
    let id = "f".repeat(64);
    let case = Case::new().with(|daemon| {
        daemon
            .container("mine", &id, Some("7"))
            .container("theirs", "abc", None)
            .container("other-sandbox", "def", Some("8"))
            .with("/exec/e1/json", json!({ "ContainerID": "theirs" }))
            .with("/exec/e2/json", json!({ "ContainerID": "mine" }))
    });
    let (target, _) = case.send("POST", "/v1.47/containers/mine/start", None).expect("mine");
    assert_eq!(target, format!("/v1.47/containers/{id}/start"), "the request goes on by id");
    for name in ["theirs", "other-sandbox", "missing"] {
        assert!(case.send("POST", &format!("/containers/{name}/exec"), Some(json!({ "Cmd": ["sh"] }))).is_err(), "{name}");
        assert!(case.send("GET", &format!("/containers/{name}/json"), None).is_err(), "{name}");
        assert!(case.send("DELETE", &format!("/containers/{name}"), None).is_err(), "{name}");
    }
    assert!(case.send("POST", "/exec/e1/start", None).is_err());
    assert!(case.send("POST", "/exec/e2/start", None).is_ok());
    assert!(case.send("POST", "/containers/mine/exec", Some(json!({ "Cmd": ["sh"], "Privileged": true }))).is_err());
    assert!(case.send("POST", "/containers/mine/start", Some(json!({ "Binds": ["/:/host"] }))).is_err());
    assert!(case.send("POST", "/commit?container=theirs", None).is_err());
    let connect = json!({ "Container": "theirs" });
    assert!(case.send("POST", "/networks/net/connect", Some(connect)).is_err());
}

#[test]
fn lists_and_prunes_show_only_the_workspace() {
    let case = Case::new();
    let filters = |target: &str| {
        let target = case.send(if target.contains("prune") { "POST" } else { "GET" }, target, None).expect("allowed").0;
        let query = target.split_once("filters=").expect("filters").1;
        serde_json::from_str::<Value>(&http::percent_decode(query, true).expect("decoded")).expect("json")
    };
    assert_eq!(filters("/containers/json?all=1"), json!({ "label": [format!("{LABEL}=7")] }));
    let given = http::percent_encode(&json!({ "label": ["app=web"] }).to_string());
    assert_eq!(filters(&format!("/containers/json?filters={given}")), json!({ "label": ["app=web", format!("{LABEL}=7")] }));
    let given = http::percent_encode(&json!({ "status": { "exited": true } }).to_string());
    assert_eq!(filters(&format!("/volumes/prune?filters={given}")), json!({ "status": { "exited": true }, "label": { format!("{LABEL}=7"): true } }));
    assert!(case.send("GET", "/containers/json?filters=%7B%7D&filters=%7B%7D", None).is_err(), "the daemon reads only the first");
}

#[test]
fn named_volumes_are_the_workspace_own() {
    let case = Case::new().with(|daemon| daemon.volume("theirs", None).volume("mine", Some("7")));
    assert!(case.create(json!({ "Binds": ["theirs:/data"] })).is_err());
    assert!(case.create(json!({ "Mounts": [{ "Type": "volume", "Source": "theirs", "Target": "/data" }] })).is_err());
    assert!(case.create(json!({ "Binds": ["mine:/data"] })).is_ok());
    assert!(case.create(json!({ "Binds": ["new-one:/data"] })).is_ok());
    let calls = case.daemon.calls.lock().expect("calls");
    let made = calls.iter().find(|(method, path, _)| method == "POST" && path == "/volumes/create").expect("made here");
    let body: Value = serde_json::from_str(made.2.as_deref().expect("body")).expect("json");
    assert_eq!(body, json!({ "Name": "new-one", "Labels": { LABEL: "7" } }), "with the label, before the daemon makes it without");
    drop(calls);
    assert!(case.send("DELETE", "/volumes/theirs", None).is_err());
    assert!(case.send("DELETE", "/volumes/mine", None).is_ok());
}

#[test]
fn bodies_are_read_only_where_they_are_checked() {
    assert!(inspects_body("POST", "/v1.47/containers/create?name=x"));
    assert!(inspects_body("POST", "/containers/abc/exec"));
    assert!(!inspects_body("POST", "/build"));
    assert!(!inspects_body("PUT", "/containers/abc/archive?path=/"));
}

fn head(text: &str) -> std::io::Result<Option<http::Head>> {
    http::read_head(&mut BufReader::new(text.as_bytes()), false)
}

#[test]
fn requests_are_read_strictly() {
    assert!(head("GET /_ping HTTP/1.1\r\nHost: x\r\n\r\n").expect("valid").is_some());
    assert!(head("GET /_ping HTTP/1.1\nHost: x\n\n").is_err(), "bare line feeds");
    assert!(head("GET /_ping HTTP/1.1\r\nHost : x\r\n\r\n").is_err(), "space before the colon");
    assert!(head("GET /_ping HTTP/1.1\r\nA: b\r\n folded\r\n\r\n").is_err());
    assert!(head("GET /_ping HTTP/1.0\r\n\r\n").is_err());
    let both = head("POST /build HTTP/1.1\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n").expect("read").expect("head");
    assert!(http::request_framing(&both).is_err());
    let twice = head("POST /build HTTP/1.1\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\n").expect("read").expect("head");
    assert!(http::request_framing(&twice).is_err());
    let odd = head("POST /build HTTP/1.1\r\nTransfer-Encoding: gzip, chunked\r\n\r\n").expect("read").expect("head");
    assert!(http::request_framing(&odd).is_err());
}

#[test]
fn chunks_are_written_anew() {
    let mut reader = BufReader::new(&b"3;ext=1\r\nabc\r\n2\r\nde\r\n0\r\nTrailer: x\r\n\r\nGET /next"[..]);
    let mut out = Vec::new();
    http::copy_body(&mut reader, &mut out, Framing::Chunked).expect("copied");
    assert_eq!(out, b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n");
    let mut rest = String::new();
    reader.read_to_string(&mut rest).expect("rest");
    assert_eq!(rest, "GET /next", "what follows the body is not passed on");
    let mut bad = BufReader::new(&b"zz\r\nabc\r\n"[..]);
    assert!(http::copy_body(&mut bad, &mut Vec::new(), Framing::Chunked).is_err());
}

/// A daemon on a socket that answers every request with what it received.
fn echo_daemon(socket: &std::path::Path) -> Arc<Mutex<Vec<String>>> {
    let listener = UnixListener::bind(socket).expect("bind");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let record = record.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let Ok(Some(head)) = http::read_head(&mut reader, false) else { return };
                let framing = http::request_framing(&head).expect("framing");
                let body = http::read_body(&mut reader, framing, 1 << 20).expect("body");
                let line = format!("{} {} {}", head.first, head.second, String::from_utf8_lossy(&body));
                record.lock().expect("seen").push(line.clone());
                let mut stream = stream;
                if head.second.contains("/json") && head.second.starts_with("/containers/") {
                    let answer = json!({ "Id": "abc", "Config": { "Labels": { LABEL: "7" } } }).to_string();
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
                    return;
                }
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{line}", line.len());
            });
        }
    });
    seen
}

fn exchange(socket: &std::path::Path, request: &str) -> String {
    let mut stream = UnixStream::connect(socket).expect("connect");
    stream.write_all(request.as_bytes()).expect("write");
    let mut answer = String::new();
    BufReader::new(stream).read_to_string(&mut answer).expect("read");
    answer
}

#[test]
fn the_proxy_passes_on_what_is_allowed_and_answers_the_rest() {
    let folder = temporary();
    let daemon_socket = folder.join("daemon.sock");
    let seen = echo_daemon(&daemon_socket);
    let project = temporary();
    let scope = Scope { workspace: 7, roots: vec![project] };
    let socket = folder.join("proxy.sock");
    let proxy = Proxy::start(&socket, scope, DaemonSocket { fixed: Some(daemon_socket) }).expect("proxy");

    let answer = exchange(&socket, "GET /v1.47/_ping HTTP/1.1\r\nHost: docker\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

    let body = r#"{"Image":"alpine","HostConfig":{"Privileged":true}}"#;
    let request = format!("POST /v1.47/containers/create HTTP/1.1\r\nHost: docker\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let answer = exchange(&socket, &request);
    assert!(answer.starts_with("HTTP/1.1 403") && answer.contains("privileged"), "{answer}");

    // A second request on the same connection is never read.
    let body = r#"{"Image":"alpine"}"#;
    let request = format!(
        "POST /containers/create HTTP/1.1\r\nHost: docker\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}POST /plugins/pull HTTP/1.1\r\nHost: docker\r\n\r\n",
        body.len()
    );
    let answer = exchange(&socket, &request);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let seen_now = seen.lock().expect("seen").clone();
    assert!(seen_now.iter().any(|line| line.contains(LABEL) && line.contains("MKNOD")), "{seen_now:?}");
    assert!(!seen_now.iter().any(|line| line.contains("plugins")), "{seen_now:?}");

    let chunked = "POST /build HTTP/1.1\r\nHost: docker\r\nTransfer-Encoding: chunked\r\n\r\n4\r\ntar!\r\n0\r\n\r\n";
    let answer = exchange(&socket, chunked);
    assert!(answer.contains("tar!"), "{answer}");

    drop(proxy);
    assert!(UnixStream::connect(&socket).is_err(), "a stopped proxy leaves no socket");
}

