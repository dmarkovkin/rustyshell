//! A session that opens when it is needed and closes when it was not for a while.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::process::Killer;
use super::{Error, RemotePath, SILENCE, Session};

/// How long a session over a terminal's connection rests before it closes. `ssh` in the terminal
/// waits for it: a longer rest would hold up the end of a terminal whose shell has exited.
const REST_SHARED: Duration = Duration::from_secs(3);
/// The same for a session with a connection of its own, which takes a sign-in to open again.
const REST_OWN: Duration = Duration::from_secs(120);
/// How long a connection of its own is waited for while a terminal's could be used instead.
const PATIENCE: Duration = Duration::from_secs(10);
/// How often a resting session is looked at.
const LOOK: Duration = Duration::from_millis(500);
/// How long a cancelled session may take to tidy up before it is cut off.
const TIDY: Duration = Duration::from_secs(5);

/// The commands that can open a session.
pub struct Ways {
    /// Signs in by itself.
    pub own: Command,
    /// Goes over a terminal's connection, if there is one. What is typed there then waits behind
    /// the files, and `ssh` no longer marks the connection as one that must not lag, so this is
    /// for servers that do not let the other in.
    pub shared: Option<Command>,
}

/// Opens a session, as things are when it is needed.
#[derive(Clone)]
pub struct Opener {
    ways: Arc<dyn Fn() -> Ways + Send + Sync>,
    /// The server did not let a connection of its own in, which is not tried each time.
    refused: Arc<AtomicBool>,
}

impl Opener {
    pub fn new(ways: impl Fn() -> Ways + Send + Sync + 'static, refused: Arc<AtomicBool>) -> Self {
        Self { ways: Arc::new(ways), refused }
    }

    /// The session, and how long it may rest.
    fn open(&self, cancel: &Arc<AtomicBool>) -> Result<(Session, Duration), Error> {
        let Ways { own, shared } = (self.ways)();
        let Some(shared) = shared else { return Ok((Session::start(own, SILENCE, cancel.clone())?, REST_OWN)) };
        if !self.refused.load(Ordering::Acquire) {
            match Session::start(own, PATIENCE, cancel.clone()) {
                Ok(session) => return Ok((session, REST_OWN)),
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => {}
            }
        }
        let session = Session::start(shared, SILENCE, cancel.clone())?;
        self.refused.store(true, Ordering::Release);
        Ok((session, REST_SHARED))
    }
}

struct Open {
    session: Session,
    used: Instant,
    rest: Duration,
}

/// One session at a time, for one piece of work at a time.
#[derive(Default)]
pub struct Channel {
    open: Mutex<Option<Open>>,
    /// Apart from the session, which is taken while it works.
    killer: Mutex<Option<Killer>>,
    /// Set for good: no session opens here any more.
    ended: Arc<AtomicBool>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Channel {
    /// Has `work` use the session, opened with `opener` if none is. A session found dead that
    /// had rested is opened again once: a server or a network may have dropped it meanwhile.
    pub fn with<T>(self: &Arc<Self>, opener: &Opener, cancel: &Arc<AtomicBool>, work: impl FnMut(&mut Session) -> Result<T, Error>) -> Result<T, Error> {
        self.work(opener, cancel, true, work)
    }

    /// The same for work that must not be done twice, such as copying. Whether the session still
    /// lives is found out first.
    pub fn once<T>(self: &Arc<Self>, opener: &Opener, cancel: &Arc<AtomicBool>, work: impl FnMut(&mut Session) -> Result<T, Error>) -> Result<T, Error> {
        self.with(opener, cancel, |session| session.resolve(&RemotePath::new(".")))?;
        self.work(opener, cancel, false, work)
    }

    fn work<T>(self: &Arc<Self>, opener: &Opener, cancel: &Arc<AtomicBool>, again: bool, mut work: impl FnMut(&mut Session) -> Result<T, Error>) -> Result<T, Error> {
        let mut open = lock(&self.open);
        loop {
            if cancel.load(Ordering::Acquire) || self.ended.load(Ordering::Acquire) {
                return Err(Error::Cancelled);
            }
            let rested = again && open.is_some();
            let current = match &mut *open {
                Some(current) => current,
                none => {
                    let (session, rest) = opener.open(&self.ended)?;
                    *lock(&self.killer) = session.killer();
                    self.close_after_rest();
                    none.insert(Open { session, used: Instant::now(), rest })
                }
            };
            // From here on whoever ends the channel finds the program to end.
            if self.ended.load(Ordering::Acquire) {
                self.close(&mut open);
                return Err(Error::Cancelled);
            }
            current.session.cancelled_by(cancel.clone());
            let result = work(&mut current.session);
            current.used = Instant::now();
            if self.ended.load(Ordering::Acquire) {
                self.close(&mut open);
                return result;
            }
            let Err(error) = &result else { return result };
            if error.ends_session() {
                self.close(&mut open);
                if rested {
                    continue;
                }
            }
            return result;
        }
    }

    /// Closes the session, and lets no other one open. Work under way is cut off, after a moment
    /// to `tidy` up what it leaves on the server.
    pub fn end(self: &Arc<Self>, tidy: bool) {
        self.ended.store(true, Ordering::Release);
        if let Ok(mut open) = self.open.try_lock() {
            self.close(&mut open);
        } else if tidy {
            let channel = self.clone();
            self.cut_off_later(move || channel.open.try_lock().is_ok());
        } else if let Some(killer) = &*lock(&self.killer) {
            killer.kill();
        }
    }

    fn close(&self, open: &mut Option<Open>) {
        *open = None;
        *lock(&self.killer) = None;
    }

    fn close_after_rest(self: &Arc<Self>) {
        let channel = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(LOOK);
                let Some(channel) = channel.upgrade() else { return };
                // One at work is not resting.
                let Ok(mut open) = channel.open.try_lock() else { continue };
                match &*open {
                    None => return,
                    Some(current) if current.used.elapsed() > current.rest => {
                        channel.close(&mut open);
                        return;
                    }
                    Some(_) => {}
                }
            }
        });
    }

    /// Cuts off what does not end by itself, such as a write into a network that is gone.
    /// `done` tells whether the cancelled work has ended.
    pub fn cut_off_later(self: &Arc<Self>, done: impl Fn() -> bool + Send + 'static) {
        let channel = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(TIDY);
            if !done()
                && let Some(killer) = &*lock(&channel.killer)
            {
                killer.kill();
            }
        });
    }
}
