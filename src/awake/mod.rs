//! Keeps a Windows computer awake and its screen unlocked while the user wants it, such as
//! during a long agent run: the system and display stay required, and the mouse moves by a pixel
//! and back every half minute, as idle-lock policies watch for input. Dropping the guard ends it.

#[cfg(windows)]
mod windows;

pub struct KeepAwake {
    #[cfg(windows)]
    _nudger: windows::Nudger,
}

impl KeepAwake {
    /// Only Windows offers it; the switch is not shown elsewhere.
    pub const AVAILABLE: bool = cfg!(windows);

    pub fn start() -> Result<Self, String> {
        #[cfg(windows)]
        {
            Ok(Self { _nudger: windows::Nudger::start() })
        }
        #[cfg(not(windows))]
        {
            Err("Keeping awake is available on Windows only.".to_owned())
        }
    }
}
