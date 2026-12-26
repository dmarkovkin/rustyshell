//! The program that carries a session, and what it says when it cannot.

use std::io::Read;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::{Error, plain};

/// How much of what the program complains about is kept.
const MAX_COMPLAINT: u64 = 16 * 1024;
/// How long the last words of a program that ended are waited for.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// Ends the program from another thread.
#[derive(Clone)]
pub struct Killer(Arc<Mutex<Child>>);

impl Killer {
    pub fn kill(&self) {
        let _ = self.0.lock().unwrap_or_else(PoisonError::into_inner).kill();
    }
}

pub struct Process {
    child: Arc<Mutex<Child>>,
    complaint: Arc<Mutex<Option<String>>>,
}

impl Process {
    pub fn start(mut command: Command) -> Result<(Self, ChildStdout, ChildStdin), Error> {
        let program = command.get_program().to_string_lossy().into_owned();
        let failed = |error: std::io::Error| Error::Lost(format!("Cannot run {program}: {error}."));
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
        let (Some(input), Some(output), Some(errors)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err(Error::Lost(format!("Cannot run {program}.")));
        };
        let complaint = Arc::new(Mutex::new(None));
        let heard = complaint.clone();
        std::thread::spawn(move || {
            let mut errors = errors;
            let mut words = Vec::new();
            let _ = errors.by_ref().take(MAX_COMPLAINT).read_to_end(&mut words);
            *heard.lock().unwrap_or_else(PoisonError::into_inner) = Some(String::from_utf8_lossy(&words).into_owned());
            // Read on, or the program would stand still once the pipe is full.
            let _ = std::io::copy(&mut errors, &mut std::io::sink());
        });
        Ok((Self { child: Arc::new(Mutex::new(child)), complaint }, output, input))
    }

    pub fn killer(&self) -> Killer {
        Killer(self.child.clone())
    }

    /// Why the program ended, in words for the user.
    pub fn reason(&self) -> Option<String> {
        let started = std::time::Instant::now();
        loop {
            let heard = self.complaint.lock().unwrap_or_else(PoisonError::into_inner).clone();
            match heard {
                Some(words) => return explain(&words),
                None if started.elapsed() > LAST_WORDS => return None,
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let child = self.child.clone();
        // Its input is closed, so it ends by itself; one that hangs is made to.
        std::thread::spawn(move || {
            let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// What to do about a sign-in that needed the user, whom the file panel cannot ask.
const SIGN_IN: &str = if cfg!(windows) {
    "The server did not let the file panel in. It cannot ask for a password: sign in with a key without a passphrase, or with one that ssh-agent holds."
} else {
    "The server did not let the file panel in. It cannot ask for a password itself: connect in the terminal first, then try again."
};

/// Whether the server let nobody in, which a key could change.
pub fn needs_key(error: &Error) -> bool {
    matches!(error, Error::Lost(words) if words == SIGN_IN)
}

/// What `ssh` complains about, in words that say what to do.
pub fn explain(complaint: &str) -> Option<String> {
    let has = |words: &str| complaint.contains(words);
    if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        return Some("The server's key is not the one known from before. Connect in a terminal to see what ssh says about it.".to_owned());
    }
    if has("Host key verification failed") {
        return Some("The server's key is not known yet. Connect in a terminal once and confirm it, then try again.".to_owned());
    }
    if has("Permission denied") || has("Too many authentication failures") {
        return Some(SIGN_IN.to_owned());
    }
    if has("subsystem request failed") {
        return Some("The server does not offer its files (it has no SFTP).".to_owned());
    }
    let last = complaint.lines().map(plain).rfind(|line| !line.is_empty())?;
    Some(format!("ssh: {}", last.strip_prefix("ssh: ").unwrap_or(&last)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complaints_of_ssh_say_what_to_do() {
        let said = |words: &str| explain(words).expect("words");
        assert_eq!(said("me@host: Permission denied (publickey,password).\r\n"), SIGN_IN);
        assert!(said("Host key verification failed.").contains("not known yet"));
        assert!(said("@@@\nWARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key verification failed.").contains("not the one"));
        assert!(said("subsystem request failed on channel 0").contains("SFTP"));
        assert_eq!(said("noise\nssh: connect to host a port 22: Connection refused\n\n"), "ssh: connect to host a port 22: Connection refused");
        assert_eq!(said("a\x1b[2Jb"), "ssh: a [2Jb");
        assert_eq!(explain("\n"), None);
    }
}
