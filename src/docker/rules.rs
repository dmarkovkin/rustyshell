//! Which Docker API requests a sandbox may make, and how they are changed on the way.
//!
//! Whoever reaches the daemon unchecked is root on the host: a container can mount `/`, run
//! privileged or join the host's namespaces. So everything not listed here is refused, and what
//! is listed keeps a container where the sandbox already is:
//!
//! - a container mounts only the project folder or a writable folder of the workspace, each
//!   whole, as everything below them can be swapped for a link by the sandbox before the
//!   container starts;
//! - no privileges, host namespaces, devices, extra capabilities but harmless ones, or security
//!   options but `no-new-privileges`, and never `mknod`, as a device file left in the project
//!   would open the host's disks to the sandbox;
//! - containers, volumes and networks get a label with the workspace, and only those that wear
//!   it can be inspected, entered, changed or removed, so the user's own containers, which may
//!   mount anything, stay out of reach. Lists show only them. Images are shared.
//!
//! The daemon reads JSON field names without regard to case, so the checks do too, and a body
//! that names a field twice in different cases is refused. Checked bodies are sent as written
//! anew, so the daemon reads exactly what was checked.

use std::path::Path;

use serde_json::{Map, Value, json};

pub use super::Scope;
use super::http::{percent_decode, percent_encode};

/// The label that marks what a workspace's sandbox made.
pub const LABEL: &str = "rustyshell.workspace";
/// The largest JSON body checked.
pub const MAX_BODY: usize = 1024 * 1024;

/// Capabilities a container may add: Docker's defaults and a few that reach nothing outside
/// the container. `MKNOD` is not among them.
const CAPABILITIES: [&str; 17] = [
    "CHOWN",
    "DAC_OVERRIDE",
    "FOWNER",
    "FSETID",
    "KILL",
    "SETGID",
    "SETUID",
    "SETPCAP",
    "NET_BIND_SERVICE",
    "NET_RAW",
    "SYS_CHROOT",
    "AUDIT_WRITE",
    "SETFCAP",
    "NET_ADMIN",
    "SYS_PTRACE",
    "SYS_NICE",
    "IPC_LOCK",
];

impl Scope {
    fn label(&self) -> String {
        self.workspace.to_string()
    }
}

/// The daemon, asked about what a request names.
pub trait Daemon {
    /// Sends a request with an optional JSON body and returns the status and body of the answer.
    fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> Result<(u16, Vec<u8>), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub message: String,
}

fn refuse<T>(message: impl AsRef<str>) -> Result<T, Refusal> {
    Err(Refusal { status: 403, message: format!("rustyshell: {}", message.as_ref()) })
}

fn malformed<T>(message: impl AsRef<str>) -> Result<T, Refusal> {
    Err(Refusal { status: 400, message: format!("rustyshell: {}", message.as_ref()) })
}

/// A request as the proxy passes it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reviewed {
    pub target: String,
    /// The body written anew, when it was checked.
    pub body: Option<Vec<u8>>,
}

struct Target {
    /// The API version, such as `/v1.47`, or nothing.
    prefix: String,
    segments: Vec<String>,
    query: Vec<(String, String)>,
}

impl Target {
    /// Takes only plain paths: no escapes, empty or dot segments, which routers clean up or
    /// decode differently than this does.
    fn parse(target: &str) -> Result<Self, Refusal> {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let plain = path.starts_with('/') && !path.contains(['%', '\\', '#']) && !query.contains(['#', ';']);
        let mut segments: Vec<String> = path.get(1..).unwrap_or("").split('/').map(str::to_owned).collect();
        if !plain || segments.iter().any(|segment| segment.is_empty() || segment == "." || segment == "..") {
            return malformed(format!("The path {path} is not one this proxy takes."));
        }
        let version = |segment: &str| segment.strip_prefix('v').is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.'));
        let prefix = if segments.len() > 1 && version(&segments[0]) { format!("/{}", segments.remove(0)) } else { String::new() };
        let mut pairs = Vec::new();
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            match (percent_decode(name, true), percent_decode(value, true)) {
                (Some(name), Some(value)) => pairs.push((name, value)),
                _ => return malformed("The query has a malformed escape."),
            }
        }
        Ok(Self { prefix, segments, query: pairs })
    }

    fn path(&self) -> String {
        format!("/{}", self.segments.join("/"))
    }

    fn values(&self, name: &str) -> Vec<&str> {
        self.query.iter().filter(|(key, _)| key == name).map(|(_, value)| value.as_str()).collect()
    }

    /// The one value of `name`. The daemon reads the first of several, so several are refused.
    fn single(&self, name: &str) -> Result<Option<&str>, Refusal> {
        match self.values(name).as_slice() {
            [] => Ok(None),
            [value] => Ok(Some(value)),
            _ => malformed(format!("The query names {name} more than once.")),
        }
    }

    fn set(&mut self, name: &str, value: String) {
        self.query.retain(|(key, _)| key != name);
        self.query.push((name.to_owned(), value));
    }

    fn text(&self) -> String {
        let mut text = format!("{}{}", self.prefix, self.path());
        if !self.query.is_empty() {
            let pairs: Vec<String> = self.query.iter().map(|(name, value)| format!("{}={}", percent_encode(name), percent_encode(value))).collect();
            text.push('?');
            text.push_str(&pairs.join("&"));
        }
        text
    }

    /// Narrows a list or a prune to what wears the workspace's label.
    fn add_label_filter(&mut self, scope: &Scope) -> Result<(), Refusal> {
        let label = format!("{LABEL}={}", scope.label());
        let mut filters = match self.single("filters")? {
            Some(text) if !text.trim().is_empty() => match serde_json::from_str::<Value>(text) {
                Ok(Value::Object(filters)) => filters,
                _ => return malformed("The filters are not a JSON object."),
            },
            _ => Map::new(),
        };
        // The daemon takes either form, but not both in one.
        let objects = filters.values().any(Value::is_object);
        match filters.get_mut("label") {
            None if objects => {
                filters.insert("label".to_owned(), json!({ label: true }));
            }
            None => {
                filters.insert("label".to_owned(), json!([label]));
            }
            Some(Value::Array(labels)) => labels.push(Value::String(label)),
            Some(Value::Object(labels)) => {
                labels.insert(label, Value::Bool(true));
            }
            Some(_) => return malformed("The label filter is neither a list nor an object."),
        }
        self.set("filters", Value::Object(filters).to_string());
        Ok(())
    }
}

/// Whether the proxy reads the body of a request to `target` before passing it on.
pub fn inspects_body(method: &str, target: &str) -> bool {
    let Ok(target) = Target::parse(target) else { return false };
    let segments: Vec<&str> = target.segments.iter().map(String::as_str).collect();
    matches!(
        (method, segments.as_slice()),
        ("POST", ["containers", "create"] | ["containers", _, "exec" | "start"] | ["volumes" | "networks", "create"] | ["networks", _, "connect" | "disconnect"])
    )
}

/// Checks a request and returns it as it goes on, or why it may not.
pub fn review(method: &str, target: &str, body: Option<&[u8]>, scope: &Scope, daemon: &dyn Daemon) -> Result<Reviewed, Refusal> {
    let mut target = Target::parse(target)?;
    let body = body.unwrap_or_default();
    let segments: Vec<String> = target.segments.clone();
    let segments: Vec<&str> = segments.iter().map(String::as_str).collect();
    let mut checked = None;
    match (method, segments.as_slice()) {
        ("GET" | "HEAD", ["_ping"]) | ("GET", ["version" | "info" | "events"] | ["system", "df"]) | ("POST", ["auth"]) => {}
        // Images are shared with the user's own Docker, and reach nothing by themselves.
        (_, ["images", _, ..]) | ("GET", ["distribution", _, ..]) => {}
        ("POST", ["build"]) => {
            let shared = |mode: &&str| mode.eq_ignore_ascii_case("host") || mode.starts_with("container:");
            if target.values("networkmode").iter().any(shared) {
                return refuse("A build may not use the host's network or a container's.");
            }
            if target.values("cgroupparent").iter().any(|parent| !parent.is_empty()) {
                return refuse("A build may not choose its cgroup.");
            }
        }
        // BuildKit, which speaks gRPC there and goes unchecked: whether a build may use the
        // host's network is up to the daemon's entitlements. The session is the other way
        // round, the daemon asking the client for the build's files.
        ("POST", ["build", "prune" | "cancel"] | ["session" | "grpc"]) => {}
        ("POST", ["commit"]) => {
            let Some(name) = target.single("container")? else { return malformed("No container to commit.") };
            let id = owned_container(daemon, scope, name)?;
            target.set("container", id);
        }
        ("GET", ["containers", "json"] | ["volumes"]) | ("POST", ["containers" | "volumes" | "networks", "prune"]) => target.add_label_filter(scope)?,
        ("POST", ["containers", "create"]) => checked = Some(review_create(body, scope, daemon)?),
        (_, ["containers", name, rest @ ..]) => {
            target.segments[1] = owned_container(daemon, scope, name)?;
            match (method, rest) {
                ("POST", ["exec"]) => checked = Some(review_exec(body)?),
                ("POST", ["start"]) => review_start(body)?,
                _ => {}
            }
        }
        (_, ["exec", id, "start" | "resize" | "json"]) => owned_exec(daemon, scope, id)?,
        ("POST", ["volumes", "create"]) => checked = Some(review_volume(body, scope)?),
        ("GET" | "DELETE" | "PUT", ["volumes", name]) => owned_volume(daemon, scope, name)?,
        ("GET", ["networks"] | ["networks", _]) => {}
        ("POST", ["networks", "create"]) => checked = Some(labelled(body, scope)?),
        ("DELETE", ["networks", name]) => target.segments[1] = owned_network(daemon, scope, name)?,
        ("POST", ["networks", _, "connect" | "disconnect"]) => checked = Some(review_connect(body, scope, daemon)?),
        _ => return refuse(format!("Sandboxes may not use {method} {}.", target.path())),
    }
    Ok(Reviewed { target: target.text(), body: checked })
}

/// A field name as the daemon compares it: Go folds case, and with it `ſ` to `s` and the
/// Kelvin sign to `k`.
fn fold(name: &str) -> String {
    name.chars()
        .map(|character| match character {
            'ſ' => 's',
            'K' => 'k',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Refuses objects anywhere that name a field twice, in whatever case.
fn check_unique(value: &Value) -> Result<(), Refusal> {
    match value {
        Value::Object(map) => {
            let mut seen = std::collections::HashSet::new();
            for (name, value) in map {
                if !seen.insert(fold(name)) {
                    return malformed(format!("The body names {name} twice."));
                }
                check_unique(value)?;
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(check_unique),
        _ => Ok(()),
    }
}

fn parse_object(body: &[u8]) -> Result<Map<String, Value>, Refusal> {
    let value: Value = match serde_json::from_slice(body) {
        Ok(value) => value,
        Err(error) => return malformed(format!("The body is not JSON: {error}")),
    };
    check_unique(&value)?;
    match value {
        Value::Object(map) => Ok(map),
        _ => malformed("The body is not a JSON object."),
    }
}

fn key(map: &Map<String, Value>, name: &str) -> Option<String> {
    let folded = fold(name);
    map.keys().find(|key| fold(key) == folded).cloned()
}

/// A field, with `null` as missing, as Go reads it.
fn field<'a>(map: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    key(map, name).and_then(|key| map.get(&key)).filter(|value| !value.is_null())
}

/// A field that is an object, made when missing, under the name it already has.
fn object<'a>(map: &'a mut Map<String, Value>, name: &str) -> Result<&'a mut Map<String, Value>, Refusal> {
    let key = key(map, name).unwrap_or_else(|| name.to_owned());
    let value = map.entry(key).or_insert(Value::Null);
    if value.is_null() {
        *value = Value::Object(Map::new());
    }
    match value {
        Value::Object(object) => Ok(object),
        _ => malformed(format!("{name} is not an object.")),
    }
}

fn string<'a>(map: &'a Map<String, Value>, name: &str) -> Result<&'a str, Refusal> {
    match field(map, name) {
        None => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => malformed(format!("{name} is not a string.")),
    }
}

fn strings(map: &Map<String, Value>, name: &str) -> Result<Vec<String>, Refusal> {
    match field(map, name) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).map_or_else(|| malformed(format!("{name} holds something other than text.")), Ok))
            .collect(),
        Some(_) => malformed(format!("{name} is not a list.")),
    }
}

fn set_strings(map: &mut Map<String, Value>, name: &str, values: Vec<String>) {
    let key = key(map, name).unwrap_or_else(|| name.to_owned());
    map.insert(key, Value::Array(values.into_iter().map(Value::String).collect()));
}

fn refuse_true(map: &Map<String, Value>, name: &str, what: &str) -> Result<(), Refusal> {
    match field(map, name) {
        None | Some(Value::Bool(false)) => Ok(()),
        Some(Value::Bool(true)) => refuse(what),
        Some(_) => malformed(format!("{name} is not true or false.")),
    }
}

fn refuse_present(map: &Map<String, Value>, name: &str, what: &str) -> Result<(), Refusal> {
    match field(map, name) {
        None => Ok(()),
        Some(Value::Array(items)) if items.is_empty() => Ok(()),
        Some(Value::Object(items)) if items.is_empty() => Ok(()),
        Some(Value::String(text)) if text.is_empty() => Ok(()),
        Some(_) => refuse(what),
    }
}

fn written(map: Map<String, Value>) -> Vec<u8> {
    Value::Object(map).to_string().into_bytes()
}

/// Puts the workspace's label on what is made, over any the request brings.
fn add_label(map: &mut Map<String, Value>, scope: &Scope) -> Result<(), Refusal> {
    object(map, "Labels")?.insert(LABEL.to_owned(), Value::String(scope.label()));
    Ok(())
}

fn labelled(body: &[u8], scope: &Scope) -> Result<Vec<u8>, Refusal> {
    let mut map = parse_object(body)?;
    add_label(&mut map, scope)?;
    Ok(written(map))
}

/// Looks something up; `None` when the daemon does not know it.
fn inspect(daemon: &dyn Daemon, path: &str) -> Result<Option<Value>, Refusal> {
    match daemon.call("GET", path, None) {
        Ok((200, body)) => serde_json::from_slice(&body).map(Some).or_else(|_| malformed("The daemon's answer is not JSON.")),
        Ok((404, _)) => Ok(None),
        Ok((status, body)) => Err(Refusal { status, message: String::from_utf8_lossy(&body).trim().to_owned() }),
        Err(error) => Err(Refusal { status: 502, message: error }),
    }
}

fn owner(value: &Value, labels: &str) -> Option<String> {
    value.pointer(labels).and_then(|labels| labels.get(LABEL)).and_then(Value::as_str).map(str::to_owned)
}

fn not_found<T>(kind: &str, name: &str) -> Result<T, Refusal> {
    Err(Refusal { status: 404, message: format!("No such {kind}: {name}") })
}

fn not_ours<T>(kind: &str, name: &str) -> Result<T, Refusal> {
    refuse(format!("The {kind} {name} was not made in this workspace's sandbox."))
}

/// The full id of a container the workspace made. The request goes on with the id, so a name
/// that changes hands meanwhile cannot redirect it.
fn owned_container(daemon: &dyn Daemon, scope: &Scope, name: &str) -> Result<String, Refusal> {
    let Some(value) = inspect(daemon, &format!("/containers/{}/json", percent_encode(name)))? else { return not_found("container", name) };
    let id = value.get("Id").and_then(Value::as_str).filter(|id| id.bytes().all(|byte| byte.is_ascii_hexdigit()) && !id.is_empty());
    match (id, owner(&value, "/Config/Labels")) {
        (Some(id), Some(label)) if label == scope.label() => Ok(id.to_owned()),
        _ => not_ours("container", name),
    }
}

fn owned_exec(daemon: &dyn Daemon, scope: &Scope, id: &str) -> Result<(), Refusal> {
    let Some(value) = inspect(daemon, &format!("/exec/{}/json", percent_encode(id)))? else { return not_found("exec instance", id) };
    let Some(container) = value.get("ContainerID").and_then(Value::as_str) else { return not_ours("exec instance", id) };
    owned_container(daemon, scope, container).map(|_| ())
}

fn owned_volume(daemon: &dyn Daemon, scope: &Scope, name: &str) -> Result<(), Refusal> {
    let Some(value) = inspect(daemon, &format!("/volumes/{}", percent_encode(name)))? else { return not_found("volume", name) };
    if owner(&value, "/Labels").is_some_and(|label| label == scope.label()) { Ok(()) } else { not_ours("volume", name) }
}

fn owned_network(daemon: &dyn Daemon, scope: &Scope, name: &str) -> Result<String, Refusal> {
    let Some(value) = inspect(daemon, &format!("/networks/{}", percent_encode(name)))? else { return not_found("network", name) };
    match (value.get("Id").and_then(Value::as_str), owner(&value, "/Labels")) {
        (Some(id), Some(label)) if label == scope.label() && id.bytes().all(|byte| byte.is_ascii_alphanumeric()) => Ok(id.to_owned()),
        _ => not_ours("network", name),
    }
}

fn valid_volume_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() >= 2
        && bytes.next().is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

/// A named volume a container may use: one the workspace made, or a new one, which is made
/// here with the label, as the daemon would make it without.
fn usable_volume(daemon: &dyn Daemon, scope: &Scope, name: &str) -> Result<(), Refusal> {
    if !valid_volume_name(name) {
        return malformed(format!("{name} is not a volume name."));
    }
    if inspect(daemon, &format!("/volumes/{}", percent_encode(name)))?.is_some() {
        return owned_volume(daemon, scope, name);
    }
    let body = json!({ "Name": name, "Labels": { LABEL: scope.label() } }).to_string();
    match daemon.call("POST", "/volumes/create", Some(body.as_bytes())) {
        Ok((200 | 201, _)) => Ok(()),
        Ok((status, body)) => Err(Refusal { status, message: String::from_utf8_lossy(&body).trim().to_owned() }),
        Err(error) => Err(Refusal { status: 502, message: error }),
    }
}

/// The folder a bind mount may have as its source, as the daemon gets it: the source with its
/// links resolved must be one of the scope's folders itself.
fn bind_source(source: &str, scope: &Scope) -> Result<String, Refusal> {
    let resolved = std::fs::canonicalize(Path::new(source)).ok();
    match resolved.filter(|path| scope.roots.contains(path)) {
        Some(path) => path.to_str().map(str::to_owned).map_or_else(|| malformed("The folder's path is not UTF-8."), Ok),
        None => refuse(format!(
            "Containers may mount only the project folder or a writable folder of the workspace, each whole, not {source}. \
             Mount the project and use the path inside it."
        )),
    }
}

/// A `Binds` entry: `source:target[:options]`, where a source not starting with `/` is a volume.
fn review_bind(spec: &str, scope: &Scope, daemon: &dyn Daemon) -> Result<String, Refusal> {
    let Some((source, rest)) = spec.split_once(':') else { return Ok(spec.to_owned()) };
    if source.starts_with('/') {
        Ok(format!("{}:{rest}", bind_source(source, scope)?))
    } else {
        usable_volume(daemon, scope, source)?;
        Ok(spec.to_owned())
    }
}

fn review_mount(mount: &mut Value, scope: &Scope, daemon: &dyn Daemon) -> Result<(), Refusal> {
    let Value::Object(map) = mount else { return malformed("A mount is not an object.") };
    let source = string(map, "Source")?.to_owned();
    match string(map, "Type")? {
        "bind" => {
            let source = bind_source(&source, scope)?;
            let key = key(map, "Source").unwrap_or_else(|| "Source".to_owned());
            map.insert(key, Value::String(source));
        }
        "volume" => {
            if !source.is_empty() {
                usable_volume(daemon, scope, &source)?;
            }
            if let Some(Value::Object(options)) = field(map, "VolumeOptions") {
                refuse_present(options, "DriverConfig", "A volume mount may not choose a driver or its options.")?;
            }
        }
        "tmpfs" => {}
        other => return refuse(format!("Containers may not have {other} mounts.")),
    }
    Ok(())
}

/// A mode such as `PidMode`: the allowed values, or another container the workspace made.
fn review_mode(host: &mut Map<String, Value>, name: &str, allowed: &[&str], scope: &Scope, daemon: &dyn Daemon) -> Result<(), Refusal> {
    let mode = string(host, name)?.to_owned();
    if let Some(container) = mode.strip_prefix("container:") {
        let id = owned_container(daemon, scope, container)?;
        let key = key(host, name).unwrap_or_else(|| name.to_owned());
        host.insert(key, Value::String(format!("container:{id}")));
        return Ok(());
    }
    if allowed.contains(&mode.as_str()) || (allowed.is_empty() && !mode.eq_ignore_ascii_case("host")) {
        Ok(())
    } else {
        refuse(format!("{name} may not be {mode}."))
    }
}

fn capability(name: &str) -> String {
    let upper = name.to_ascii_uppercase();
    upper.strip_prefix("CAP_").map_or(upper.clone(), str::to_owned)
}

fn review_host(host: &mut Map<String, Value>, scope: &Scope, daemon: &dyn Daemon) -> Result<(), Refusal> {
    refuse_true(host, "Privileged", "Containers may not be privileged.")?;
    refuse_present(host, "Devices", "Containers may not have devices.")?;
    refuse_present(host, "DeviceCgroupRules", "Containers may not have device rules.")?;
    refuse_present(host, "CgroupParent", "Containers may not choose their cgroup.")?;
    refuse_present(host, "Cgroup", "Containers may not share a cgroup.")?;
    // An empty list here is no default: it uncovers everything Docker hides in /proc and /sys.
    if field(host, "MaskedPaths").is_some() || field(host, "ReadonlyPaths").is_some() {
        return refuse("Containers may not change the paths Docker hides or keeps read-only.");
    }
    if !matches!(string(host, "Runtime")?, "" | "runc") {
        return refuse("Containers may use only the default runtime.");
    }
    if !matches!(string(host, "VolumeDriver")?, "" | "local") {
        return refuse("Containers may use only the local volume driver.");
    }
    for option in strings(host, "SecurityOpt")? {
        let rest = option.strip_prefix("no-new-privileges").unwrap_or("-");
        if !matches!(rest, "" | ":true" | "=true" | ":false" | "=false") {
            return refuse(format!("Containers may not have the security option {option}."));
        }
    }
    for added in strings(host, "CapAdd")? {
        if !CAPABILITIES.contains(&capability(&added).as_str()) {
            return refuse(format!("Containers may not add the capability {added}."));
        }
    }
    let mut dropped = strings(host, "CapDrop")?;
    if !dropped.iter().any(|name| matches!(capability(name).as_str(), "MKNOD" | "ALL")) {
        dropped.push("MKNOD".to_owned());
    }
    set_strings(host, "CapDrop", dropped);

    review_mode(host, "NetworkMode", &[], scope, daemon)?;
    review_mode(host, "PidMode", &[""], scope, daemon)?;
    review_mode(host, "IpcMode", &["", "none", "private", "shareable"], scope, daemon)?;
    review_mode(host, "UTSMode", &[""], scope, daemon)?;
    review_mode(host, "UsernsMode", &[""], scope, daemon)?;
    review_mode(host, "CgroupnsMode", &["", "private"], scope, daemon)?;

    let binds = strings(host, "Binds")?.iter().map(|bind| review_bind(bind, scope, daemon)).collect::<Result<Vec<_>, _>>()?;
    if field(host, "Binds").is_some() {
        set_strings(host, "Binds", binds);
    }
    let from = strings(host, "VolumesFrom")?
        .iter()
        .map(|entry| {
            let (name, mode) = entry.split_once(':').map_or((entry.as_str(), None), |(name, mode)| (name, Some(mode)));
            let id = owned_container(daemon, scope, name)?;
            Ok(mode.map_or(id.clone(), |mode| format!("{id}:{mode}")))
        })
        .collect::<Result<Vec<_>, Refusal>>()?;
    if field(host, "VolumesFrom").is_some() {
        set_strings(host, "VolumesFrom", from);
    }
    if let Some(key) = key(host, "Mounts").filter(|key| !host[key].is_null()) {
        let Some(Value::Array(mounts)) = host.get_mut(&key) else { return malformed("Mounts is not a list.") };
        for mount in mounts {
            review_mount(mount, scope, daemon)?;
        }
    }
    Ok(())
}

fn review_create(body: &[u8], scope: &Scope, daemon: &dyn Daemon) -> Result<Vec<u8>, Refusal> {
    let mut map = parse_object(body)?;
    add_label(&mut map, scope)?;
    review_host(object(&mut map, "HostConfig")?, scope, daemon)?;
    Ok(written(map))
}

fn review_exec(body: &[u8]) -> Result<Vec<u8>, Refusal> {
    let map = parse_object(body)?;
    refuse_true(&map, "Privileged", "Commands in containers may not be privileged.")?;
    Ok(written(map))
}

/// Older API versions let a start bring a whole host configuration, which went unchecked.
fn review_start(body: &[u8]) -> Result<(), Refusal> {
    let text = String::from_utf8_lossy(body);
    match text.trim() {
        "" | "null" | "{}" => Ok(()),
        _ => refuse("Starting a container may not change its configuration."),
    }
}

/// The `local` driver with options mounts any folder of the host, `o=bind,device=/`.
fn review_volume(body: &[u8], scope: &Scope) -> Result<Vec<u8>, Refusal> {
    let mut map = parse_object(body)?;
    if !matches!(string(&map, "Driver")?, "" | "local") {
        return refuse("Volumes may use only the local driver.");
    }
    refuse_present(&map, "DriverOpts", "Volumes may not have driver options.")?;
    refuse_present(&map, "ClusterVolumeSpec", "Volumes may not be cluster volumes.")?;
    add_label(&mut map, scope)?;
    Ok(written(map))
}

/// Only the workspace's containers join or leave networks: another container could otherwise be
/// brought within reach.
fn review_connect(body: &[u8], scope: &Scope, daemon: &dyn Daemon) -> Result<Vec<u8>, Refusal> {
    let mut map = parse_object(body)?;
    let container = string(&map, "Container")?.to_owned();
    let id = owned_container(daemon, scope, &container)?;
    let key = key(&map, "Container").unwrap_or_else(|| "Container".to_owned());
    map.insert(key, Value::String(id));
    Ok(written(map))
}
