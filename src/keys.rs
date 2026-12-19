//! SSH keys in a sandbox's private home, so private repositories work without the real ones.
//!
//! Programs in the sandbox can change that home at any time, so everything there is untrusted
//! when this program, outside the sandbox, reads or writes it: links are never followed, only
//! small regular files are read, and no file is opened in a way that could wait forever.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// A key a sandbox can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub name: String,
    pub public: Option<String>,
}

const NOT_KEYS: [&str; 4] = ["known_hosts", "known_hosts.old", "config", "authorized_keys"];
const GENERATED_NAME: &str = "id_ed25519_sandbox";
/// Larger than any key, even RSA with 16384 bits.
const MAX_KEY_BYTES: u64 = 64 * 1024;
/// How a public key line starts, which a private key never does.
const PUBLIC_PREFIXES: [&str; 3] = ["ssh-", "ecdsa-", "sk-"];

pub fn folder(private_home: &Path) -> PathBuf {
    private_home.join(".ssh")
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Opens a file for reading without following a link at its end and without waiting on a pipe.
#[cfg(unix)]
fn open_untrusted(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

#[cfg(not(unix))]
fn open_untrusted(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a link"));
    }
    File::open(path)
}

/// Reads a small regular file. Links, pipes, devices and large files give `None`.
fn read_small(path: &Path) -> Option<String> {
    let file = open_untrusted(path).ok()?;
    // The type comes from the open file, so a swap after a check cannot slip anything in.
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_KEY_BYTES {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_KEY_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

/// Whether anything, even a broken link, has this name.
fn taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Makes the key folder, refusing one that is a link, which could lead outside the sandbox.
fn prepare(folder: &Path) -> Result<(), String> {
    match fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Err(format!("{} is not a plain folder.", folder.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        }
        Err(error) => return Err(error.to_string()),
    }
    set_mode(folder, 0o700).map_err(|error| error.to_string())
}

fn looks_private(text: &str) -> bool {
    text.starts_with("-----BEGIN") && text.contains("PRIVATE KEY")
}

fn is_private_key(path: &Path) -> bool {
    read_small(path).is_some_and(|text| looks_private(&text))
}

/// A public key is one line of a known type, so a private key can never be shown as one.
fn public_key(path: &Path) -> Option<String> {
    let text = read_small(path)?;
    let line = text.trim();
    let single = !line.contains(['\n', '\r']);
    (single && !looks_private(line) && PUBLIC_PREFIXES.iter().any(|prefix| line.starts_with(prefix)))
        .then(|| line.to_owned())
}

/// Writes a new file with private permissions. An existing name, even a broken link, fails
/// rather than being followed.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn list(folder: &Path) -> Vec<KeyInfo> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut keys: Vec<KeyInfo> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let usable = !name.ends_with(".pub") && !NOT_KEYS.contains(&name.as_str()) && is_private_key(&entry.path());
            usable.then(|| {
                let public = public_key(&folder.join(format!("{name}.pub")));
                KeyInfo { name, public }
            })
        })
        .collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    keys
}

/// Copies a private key, and its public half if present, without replacing anything.
pub fn import(folder: &Path, source: &Path) -> Result<String, String> {
    // The user picked the source outside the sandbox, so a link there is theirs to follow.
    let file = File::open(source).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    let mut key = String::new();
    if metadata.is_file() && metadata.len() <= MAX_KEY_BYTES {
        file.take(MAX_KEY_BYTES).read_to_string(&mut key).map_err(|error| error.to_string())?;
    }
    if !looks_private(&key) {
        return Err("That file is not a private key.".to_owned());
    }
    let name = source.file_name().ok_or("That file has no name.")?.to_string_lossy().into_owned();
    let (target, public_target) = (folder.join(&name), folder.join(format!("{name}.pub")));
    if taken(&target) || taken(&public_target) {
        return Err(format!("A key named {name} exists already."));
    }
    prepare(folder)?;
    let describe = |error: io::Error| error.to_string();
    write_new(&target, key.as_bytes(), 0o600).map_err(describe)?;
    let public = fs::read_to_string(source.with_file_name(format!("{name}.pub"))).ok();
    if let Some(public) = public.filter(|text| text.len() as u64 <= MAX_KEY_BYTES && !looks_private(text)) {
        write_new(&public_target, public.as_bytes(), 0o644).map_err(describe)?;
    }
    Ok(name)
}

/// Creates a new key without a passphrase, which a sandboxed program could not type anyway.
///
/// `ssh-keygen` writes into a fresh private folder outside the sandbox and the key is moved in
/// after, so nothing the sandbox places can redirect where the key is written.
pub fn generate(folder: &Path) -> Result<String, String> {
    prepare(folder)?;
    let name = (1..)
        .map(|number| if number == 1 { GENERATED_NAME.to_owned() } else { format!("{GENERATED_NAME}_{number}") })
        .find(|name| !taken(&folder.join(name)) && !taken(&folder.join(format!("{name}.pub"))))
        .ok_or("No free key name.")?;
    let workshop = private_workshop()?;
    let result = generate_in(&workshop, folder, &name);
    let _ = fs::remove_dir_all(&workshop);
    result.map(|()| name)
}

fn generate_in(workshop: &Path, folder: &Path, name: &str) -> Result<(), String> {
    let made = workshop.join("key");
    let status = crate::background::command("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "rustyshell sandbox", "-f"])
        .arg(&made)
        .stdin(std::process::Stdio::null())
        .status()
        .map_err(|error| format!("Cannot run ssh-keygen: {error}"))?;
    if !status.success() {
        return Err("ssh-keygen failed.".to_owned());
    }
    let read = |path: &Path| fs::read(path).map_err(|error| error.to_string());
    let describe = |error: io::Error| error.to_string();
    write_new(&folder.join(name), &read(&made)?, 0o600).map_err(describe)?;
    write_new(&folder.join(format!("{name}.pub")), &read(&made.with_extension("pub"))?, 0o644).map_err(describe)
}

/// A new folder only this user can enter, which nobody else can have prepared.
fn private_workshop() -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Only Unix sets the folder's mode.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    for _ in 0..16 {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.subsec_nanos());
        let path = std::env::temp_dir().join(format!("rustyshell-key-{}-{unique}-{nanos}", std::process::id()));
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("Cannot make a folder for the new key.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn scratch() -> PathBuf {
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("rusty-keys-{}-{unique}", std::process::id()));
        // Windows soon reuses process numbers, so a folder from an earlier run may still be there.
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("folder");
        root
    }

    #[test]
    fn a_generated_key_is_listed_with_its_public_half() {
        let home = scratch();
        let ssh = folder(&home);
        let name = generate(&ssh).expect("generate");
        let keys = list(&ssh);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].name, name);
        assert!(keys[0].public.as_deref().is_some_and(|key| key.starts_with("ssh-ed25519 ")));
        assert_ne!(generate(&ssh).expect("second"), name);
    }

    #[cfg(unix)]
    #[test]
    fn keys_and_their_folder_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let home = scratch();
        let ssh = folder(&home);
        let source = scratch().join("id_test");
        fs::write(&source, "-----BEGIN OPENSSH PRIVATE KEY-----\nx\n").expect("key");
        import(&ssh, &source).expect("import");
        let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&ssh), 0o700);
        assert_eq!(mode(&ssh.join("id_test")), 0o600);
    }

    #[test]
    fn importing_refuses_other_files_and_existing_names() {
        let home = scratch();
        let ssh = folder(&home);
        let other = scratch().join("notes.txt");
        fs::write(&other, "hello").expect("file");
        assert!(import(&ssh, &other).is_err());
        let source = scratch().join("id_x");
        fs::write(&source, "-----BEGIN OPENSSH PRIVATE KEY-----\n").expect("key");
        import(&ssh, &source).expect("first");
        assert!(import(&ssh, &source).is_err());
    }

    #[test]
    fn known_hosts_and_config_are_not_keys() {
        let ssh = folder(&scratch());
        fs::create_dir_all(&ssh).expect("folder");
        fs::write(ssh.join("known_hosts"), "-----BEGIN PRIVATE KEY-----").expect("file");
        fs::write(ssh.join("config"), "Host x").expect("file");
        assert_eq!(list(&ssh), []);
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_in_the_key_folder_does_not_block() {
        let ssh = folder(&scratch());
        fs::create_dir_all(&ssh).expect("folder");
        let pipe = std::ffi::CString::new(ssh.join("trap").to_string_lossy().as_bytes()).expect("path");
        // SAFETY: a valid path and mode.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert_eq!(list(&ssh), []);
    }

    #[cfg(unix)]
    #[test]
    fn links_planted_by_a_sandbox_are_not_followed() {
        use std::os::unix::fs::symlink;
        let outside = scratch();
        let real_key = outside.join("id_real");
        fs::write(&real_key, "-----BEGIN OPENSSH PRIVATE KEY-----\nreal\n").expect("key");
        let ssh = folder(&scratch());
        fs::create_dir_all(&ssh).expect("folder");
        symlink(&real_key, ssh.join("stolen")).expect("link");
        symlink(&real_key, ssh.join("stolen.pub")).expect("link");
        assert_eq!(list(&ssh), [], "a link to a key outside is not listed");

        // A broken link where an imported key would go must not redirect the write.
        let source = scratch().join("id_work");
        fs::write(&source, "-----BEGIN OPENSSH PRIVATE KEY-----\nwork\n").expect("key");
        let elsewhere = outside.join("written-here");
        symlink(&elsewhere, ssh.join("id_work")).expect("link");
        assert!(import(&ssh, &source).is_err());
        assert!(!elsewhere.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_key_folder_that_is_a_link_is_refused() {
        let home = scratch();
        let outside = scratch();
        std::os::unix::fs::symlink(&outside, folder(&home)).expect("link");
        assert!(generate(&folder(&home)).is_err());
        assert_eq!(fs::read_dir(&outside).expect("folder").count(), 0);
    }

    #[test]
    fn a_private_key_is_never_shown_as_the_public_half() {
        let ssh = folder(&scratch());
        fs::create_dir_all(&ssh).expect("folder");
        let private = "-----BEGIN OPENSSH PRIVATE KEY-----\nsecret\n";
        fs::write(ssh.join("id_a"), private).expect("key");
        fs::write(ssh.join("id_a.pub"), private).expect("key");
        assert_eq!(list(&ssh), [KeyInfo { name: "id_a".to_owned(), public: None }]);
    }
}
