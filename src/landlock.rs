//! Closes what a shared network leaves open to a sandbox.
//!
//! Abstract Unix sockets belong to the network namespace rather than the file system, so a
//! sandbox with network access can reach them, including the X server's. A Landlock scope
//! forbids connecting to ones created outside, and lasts through `exec`.

use std::io;

const CREATE_RULESET_VERSION: libc::c_uint = 1;
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1;
const SCOPE_SIGNAL: u64 = 2;
/// The first Landlock version with scopes.
const FIRST_ABI_WITH_SCOPES: libc::c_long = 6;

/// `struct landlock_ruleset_attr` of the kernel.
#[repr(C)]
struct RulesetAttributes {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

fn check(result: libc::c_long) -> io::Result<libc::c_long> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

/// Applies the scope to this process and everything it starts.
///
/// No file access is restricted, which is what lets `bwrap` still set up its mounts.
pub fn scope_to_this_process() -> io::Result<()> {
    // SAFETY: a null pointer and zero size with the version flag only query the kernel.
    let version = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<RulesetAttributes>(),
            0,
            CREATE_RULESET_VERSION,
        )
    };
    if check(version)? < FIRST_ABI_WITH_SCOPES {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "this kernel has no Landlock scopes"));
    }

    let attributes = RulesetAttributes {
        handled_access_fs: 0,
        handled_access_net: 0,
        scoped: SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL,
    };
    // SAFETY: the pointer and size describe a live struct with the kernel's layout.
    let ruleset = check(unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &raw const attributes,
            size_of::<RulesetAttributes>(),
            0,
        )
    })?;
    // SAFETY: plain calls with integer arguments. The ruleset descriptor is ours to close.
    unsafe {
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        let applied = check(libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0));
        libc::close(ruleset as libc::c_int);
        applied?;
    }
    Ok(())
}
