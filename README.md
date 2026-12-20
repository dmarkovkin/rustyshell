# rustyshell

A small, fast terminal workspace manager for Linux and Windows, written in Rust. It has no network code: no listeners, no remote access, no updater.

Status: workspaces with tabs, activity indicators, file preview and sandboxes on Linux.

```sh
cargo run --release              # login shell
cargo run --release -- -e vim    # a specific program
scripts/install.sh               # install with a menu entry and icon
```

Ready builds for Linux (x86_64 `.tar.gz`, run its `install.sh`) and Windows (x86_64 `.zip` with `rustyshell.exe`) are attached to each release. Building from source needs a stable Rust toolchain; sandboxes on Linux need `bubblewrap`, and git integration needs `git`.

CI (`.github/workflows/ci.yml`) runs clippy, the tests and a release build on Linux and Windows for every push and pull request, and keeps the packages as workflow artifacts. Pushing a tag `vX.Y.Z` that matches the version in `Cargo.toml` publishes them as a GitHub release. `scripts/package-linux.sh` makes the same Linux package locally.

| Keys | Action |
| --- | --- |
| Ctrl+Shift+T, Ctrl+Shift+W | New tab, close tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next tab, previous tab |
| Ctrl+Shift+PageDown, PageUp | Next workspace, previous workspace |
| Ctrl+Shift+E | Show or hide files |
| Ctrl+Shift+F | Search the open file |
| Ctrl+Shift+P | Command library |
| Ctrl+Shift+C, Ctrl+Insert | Copy |
| Ctrl+V, Shift+Insert, Ctrl+Shift+V | Paste |
| Shift+Enter, Ctrl+Enter | A new line without running, as Alt+Enter: agents, zsh and fish read it so |
| Ctrl+Shift+Plus, Minus, 0 | Zoom in, zoom out, reset |
| Shift+PageUp, Shift+PageDown | Browse history |

Drag to select, double-click for a word, triple-click for a line. Selected text goes to the primary selection, and the middle button pastes it. Hold Shift to select inside programs that use the mouse. Ctrl+click opens a web link in the system browser, and holding Ctrl over a link shows where it really leads. Ctrl+click on a printed path, such as `src/main.rs:42:7` from a compiler or grep, opens that file in the file panel at that line; only files inside the workspace's folder open.

Closing a tab ends everything attached to its terminal and confirms it: on Linux the members of the terminal's session are frozen, held so a recycled process number is never hit, killed and awaited, and if that cannot be confirmed the tab stays open and the status bar says why. On Windows the shell is ended and awaited, and closing the console ends what is attached to it. Programs that left the terminal on purpose, such as `setsid` daemons or windows opened from it, live on.

## Workspaces

A workspace is a folder with its own tabs. The list on the left survives a restart, and a workspace starts its shell when you open it. Terminals keep running while you work elsewhere, and their screens stay in memory until you quit. `+` next to Workspaces adds one, and `−` removes one, asking first if it has running terminals. Each workspace has a colored square with its first letter, and shows its branch or folder. A double click on the name of a workspace, a bookmark or a tab renames it: Enter keeps the name, Escape cancels. A workspace keeps its name across restarts. Each list, workspaces and SSH bookmarks, is a column of slots: hold Shift and drag a workspace to another slot. The slot it left stays empty, and a workspace already in the target slot moves down one, with those below it up to the next empty slot. Empty slots set workspaces apart in groups and survive a restart; hovering one shows `−`, which takes it out so the workspaces below move up. A new workspace goes after the last slot, and a removed one leaves its slot empty. Ctrl+Shift+PageDown and PageUp follow the slots. A tab's name replaces the title its program sets, and an empty name gives that title back.

The dot next to a tab or workspace shows its state: it blinks yellow while the terminal works, stays yellow once it is done with output you have not seen, is green when it is done and dark when no terminal runs. Output counts as work when it changes what the screen shows, so a waiting agent that keeps moving its cursor stays idle, and so does a program drawing its screen again for a new size or echoing a key; a background job counts as work even when it prints nothing. Output is unseen when it came while its tab was not the one shown, and showing that tab sees it. A workspace wears the most pressing state among its tabs: a question, then work, then unseen output. The Activity list in the sidebar shows every open terminal, those that ask first, then working ones, then those under `New output`, with how long each has been in its state; clicking one switches to it.

The pane above a terminal names its shell, folder and level, and the status bar shows the active workspace's level and branch and how many terminals are busy.

Workspaces and settings live in `~/.config/rustyshell/state.json` (`%APPDATA%\rustyshell` on Windows).

## Claude Code usage

With `Claude Code usage` turned on in Settings, the status bar shows what Claude Code reports: how much of the subscription's five-hour and weekly limits is used and how long until each starts over, and how full the context of the Claude Code in the shown terminal is. The limits are the subscription's, so there is one of each for all terminals, the one reported last, and it stays while any Claude Code runs. A share turns yellow from 70% and red from 90%. The numbers appear after a session's first answer and go about a minute after the last Claude Code ends; the limits come only with a subscription.

Claude Code tells these numbers only to its status line command, so turning this on adds one to its settings, `rustyshell-usage`: in `~/.claude/settings.json` and in the homes of the sandboxes. Claude Code runs it when an answer arrives and every thirty seconds besides. A status line you set yourself stays, and its usage is not shown; turning it off takes the command out again. The command is this program under another name, on the `PATH` of every terminal next to `rustyshell-link`. It prints nothing, writes the numbers to a file of its terminal and takes about a millisecond; outside rustyshell it does nothing. A sandbox can write that one file and the application reads only numbers from it.

The same switch shows when a Claude Code waits for you. A terminal's mark is green when it is done, blinks yellow while it works and blinks blue while its Claude Code asks for a permission or puts a question; the Activity list has such terminals first, under `Waiting for you`, and the status bar counts them. The mark returns to the others as soon as you type into that terminal, or when Claude Code goes on. For this the settings also get hooks, which run `rustyshell-usage hook`: at Claude Code's notifications, before and after its questions, when you send a prompt, and when it stops or ends. Hooks of your own stay, with these beside them, and turning the switch off takes these out. Claude Code tells of a permission it needs a few seconds after it asks, and only if you have not answered by then.

## Keep awake

On Windows, the cup in the status bar keeps the computer awake and the screen unlocked, for a long agent run: the system and display stay required, and the mouse moves by a pixel and back every half minute, as idle-lock policies watch for input. Press it again, or quit, to end it.

## Layout

Drag the gap between the sidebar and the terminal, or between the terminal and the file panel, to set their widths; a double click on a gap gives back the default. The widths are kept across restarts.

## Settings

`Settings` at the bottom of the sidebar chooses the shell for new tabs (the system's default, a shell found on this system such as PowerShell, Command Prompt, Git Bash, WSL, bash, zsh or fish, or any program with arguments), the terminal font and its size, the terminal colors, and, on Linux, the folders every sandbox may read. Open tabs keep their shell; pull and commit return to the chosen one.

The colors are One Dark, matching the window, or Tango, the colors of GNOME Terminal. In One Dark plain blue is dark, so programs such as mc that put light text on a blue background stay readable; bold text in one of the eight base colors is drawn in its bright twin, as in xterm, so folders that `ls` shows in bold blue stay light.

## Environment

The sliders icon in the tab bar opens a window with the workspace's environment variables. `NAME=value` saves the value in `state.json` as plain text. `NAME=$VAR` saves only the name, and each new terminal takes the value from the application's own environment. If `VAR` is not set there, the variable is left out and the window shows `not set`. `NAME=$$text` is the literal `$text`. Running terminals keep the values they started with.

A sandbox receives exactly these variables. Values in `state.json` are readable by your user, and whatever you pass into a sandbox is readable by what runs there.

An application started from the desktop menu does not see variables set in shell startup files, such as `config.fish`. Set those in `~/.config/environment.d/` instead, or start the application from a shell.

## Commands

A global library of frequent commands, opened with the list icon in the tab bar or Ctrl+Shift+P. Type an alias or part
of a command: Enter pastes the best match into the terminal without running it, `run` also
presses Enter. Saving an existing alias replaces it.

## Git

When a workspace's folder is a repository, the list shows its branch, the number of changed files and how far it is ahead or behind. The Git tab of the file panel shows the history as a graph of branches, with labels for branches, remotes and tags; it shows every branch or only the current one, with or without remotes. Its icons pull, commit, push, and switch or create a branch. Each runs in a new terminal tab of the workspace, so its output, prompts and hooks are visible, and it runs at the workspace's isolation level: a sandbox pushes with the keys and settings it has. Push sends the current branch to its upstream; a branch without one goes to `origin` under its own name and tracks it from then on. The branch window lists the local branches and the remote ones that have no local branch yet; choosing a remote one makes a local branch that tracks it. A name typed at its top makes a new branch at the current commit and switches to it; a name git would refuse, or one a local branch already has, is told there.

On Windows, `pull`, `commit`, `push` and switching branches use the shell that comes with Git for Windows.

A repository's settings can make `git` run commands, even when only its status is read. Every `git` command therefore runs at the workspace's level: a sandboxed repository is read inside its sandbox, where such a command reaches nothing outside.

Sandboxes have no access to your SSH keys. The key icon in the Git tab creates a key or imports one into the sandboxes' private home, and copies the public half for your Git host. Every program in the sandbox can read these keys, so prefer a read-only deploy key: pulling works, and a stolen key cannot push. The commit window takes the author from your global git settings (`user.name` and `user.email`); without them it asks once and remembers the answer.

The commit window lists the changed files of the workspace's folder, new files included, each with a box to leave it out. A file left out stays as it was, even if it was staged; leaving out a moved file leaves out its old name too. The commit covers only the workspace's folder, not the rest of the repository.

## Links

Terminals can work together through links, which the user makes and removes, two terminals at a time and as many as needed. The chain icon on a tab opens its link window, which lists every other open terminal of every workspace: choose one to link or unlink it. A link is not passed on: with A linked to B and B to C, A still cannot reach C. The window also sets what linked terminals may do with this one: read its screen, type into it, or type after your approval. Typing into a terminal outside a sandbox, such as a full-access shell or an SSH bookmark, waits for approval unless you choose otherwise, and each request shows the text before it runs: line breaks are marked with ⏎, as a program may take each for Enter, control characters are written out, such as `^C`, and characters that hide or reorder text are named. A request holds up to 4 KiB, a terminal may have three waiting, one can be allowed only after half a second on screen, and it goes away when its link does or after five minutes without an answer. The window warns when a link lets a sandbox read or type outside it, or lets an offline terminal pass data to one with network, and lists what happened. Terminals linked together, even only through a chain such as 1–2–3, form a group that wears one color: their tabs are outlined in it and their chains are drawn in it. A workspace shows a chain and the colors of the groups its tabs are in.

Programs in a linked terminal, such as agents, use `rustyshell-link`:

```
rustyshell-link list                    # the linked terminals and what they allow
rustyshell-link read ssh-prod -n 200    # the screen and 200 lines of history
rustyshell-link send ssh-prod "df -h" --enter
rustyshell-link wait ssh-prod           # until it stops working
rustyshell-link msg agent-2 "logs are in /tmp/x"
rustyshell-link inbox
```

Names come from the tabs, so renaming a tab renames it for its links. Each terminal has a folder of its own, which a sandbox sees read-only at `/run/rustyshell`; its first link puts a local socket there, and losing its last removes it and cuts open connections. The application knows a caller by the socket it came through, so one terminal cannot speak for another, and a terminal without links has nothing to connect to. There is no network listener. The application, not the command, keeps the limits: 64 KiB for a text, an hour for a wait, 16 open connections for a terminal. On Windows, which has no sandboxes, links use the same kind of socket, and any program of the user could reach it.

## SSH

`+` next to SSH saves a bookmark as `host`, `user@host` or `user@host:port`, and choosing it connects in a tab. The system's `ssh` does the work: passwords are typed into it and never saved, and this program has no network code of its own. Bookmarks run outside any sandbox, as `ssh` needs your keys and known hosts.

`ssh` tries only keys with standard names, such as `id_ed25519`, and those in an agent or `~/.ssh/config`. The form lists the private keys in `~/.ssh` (`%USERPROFILE%\.ssh` on Windows); a key chosen there is the only one offered when the bookmark connects. Under `Key folders` the form takes further folders with keys, typed or picked with `…`; their keys are offered beside those of `~/.ssh`, and the folders stay for later bookmarks until removed with `×`.

## Files

The panel icon in the tab bar (Ctrl+Shift+E) opens a panel with the workspace's folder tree and a read-only preview of code, Markdown, plain text and images (PNG, JPEG, GIF, WebP). Text up to 8 MiB is loaded whole, with highlighting and wrapping. Larger text files are shown plain, one line per row, and read from disk as they scroll: only every 256th line's position stays in memory, and very long lines are cut as they are read. Searching them runs in the background, through the file, up to 100,000 matches. Images stop at 64 MiB.

Text in the preview, and in a diff of the git view, is selected as in the terminal: drag, double-click for a word, triple-click for a line, and drag past the top or bottom edge to scroll. The selection goes to the primary selection, and Ctrl+C, Ctrl+Shift+C or Ctrl+Insert copies it; while it lasts, Ctrl+C does not reach the program in the terminal. A click in the terminal ends it, and Ctrl+C interrupts again. What is copied is the text as shown, so tabs are spaces and Markdown is without its marks. In a large file a selection reaches 5,000 lines from where it began.

Clicking a folder in the tree chooses it, and the folder icon below the tree opens it in the system's file manager; without a chosen folder, or once a file is clicked, it opens the workspace's folder. The code icon next to it opens that folder in an editor: in VS Code (`code`) at first, or, with several listed under `Open folders in` in Settings, in the one picked from its menu. Each line there is `name = program and arguments`, such as `Zed = zed`; the folder is passed after the arguments, and a name already listed is replaced. Only folders inside the workspace's folder open, as their real paths. These programs run outside any sandbox, with your access: VS Code's workspace trust asks before it runs what a sandboxed project's settings ask for.

The arrow next to the selected file opens it in the program the system associates with its type, such as a PDF viewer or an office suite. Programs, scripts, shortcuts, installers, disk images, documents with macros and executable files are not started that way, whatever their name says, as a file left in a sandboxed project would then run outside the sandbox; run them in a terminal.

Files are treated as untrusted. Links in Markdown show their address and images are not fetched, raw HTML is shown as text, control characters become dots, and pipes and devices are refused, and characters that reorder the text around them become dots. The tree does not enter symbolic links.

## Isolation

Every terminal runs as you, so an ordinary program in one workspace can reach your files, your shell startup files and other terminals. Isolation keeps a workspace apart. A new workspace chooses its level in the form that adds it and starts as `sandbox`. The shield next to a workspace, and the level in the status bar, show the level in its color and open a menu to change it, which restarts its terminals.

| Level | Terminals see |
| --- | --- |
| `full` (grey) | Everything you can reach. |
| `sandbox` (green) | The system read-only, the project folder, a private home, and the network. |
| `offline` (red) | The same, without network. |

Inside a sandbox there is no real home (`.ssh`, shell history, other projects), no other process or terminal, no session bus, Wayland or X11, no inherited environment, and no way to gain privileges: `sudo` does not work. A workspace that asks for a sandbox never starts without one. It shows the reason instead.

All `sandbox` workspaces share one private home under `sandboxes/shared/home` next to `state.json`, so an agent logs in once and stays logged in. They can read and change each other's files there, but not your real home: a program in one sandboxed project can leave shell startup files or programs in that home that then run in the sandbox of another, with its project, its variables and the keys imported there. Keep a project you do not trust `offline`, which has a home of its own. Each `offline` workspace keeps its own home, as a shared one would let it pass data to a workspace with network access.

Do not bind your real agent folder, such as `~/.claude`, into a sandbox with write access: its settings can hold hooks that your ordinary agent runs outside the sandbox. To use tools installed in your home, list them in Settings under Read-only in sandboxes. Everything listed becomes readable by every sandbox. The home, the settings folder and known credential folders (`.ssh`, `.gnupg`, `.aws`, `.kube`, `.docker`, `.config/gh`, keyrings) are refused, as is a folder that holds one of them, and a path saved earlier that is now refused stops the sandbox from starting until it is removed. Other credentials are yours to keep out.

### Access

`access…` in a sandboxed workspace's level menu opens a window of what its sandbox may reach besides the project. Both settings belong to the workspace and are saved with it.

**Writable folders.** The sandbox can change these as it changes the project, at the same paths, and the folders beside them stay out of sight. The rules are a project's: the home, the settings, the folders whose files run outside, the session's sockets and credentials are refused, and so is a folder that overlaps the project or one already listed. A folder that is gone or now refused stops the sandbox from starting until it is removed. A folder shared with a workspace that has network lets an offline one pass data out.

**Docker.** Terminals get a Docker socket of their own at `/run/rustyshell-docker/docker.sock`, also at `/run/docker.sock` and `/var/run/docker.sock`, with `DOCKER_HOST` set to it. Behind it, outside the sandbox, rustyshell checks each request and passes it on to your daemon: the one `DOCKER_HOST` names for rustyshell itself if it is a local socket, else `/var/run/docker.sock`, else the rootless one in `$XDG_RUNTIME_DIR`. Whoever reaches the daemon unchecked is root on the computer, so whatever is not allowed is refused, with a message the `docker` command shows:

- A container mounts only the project folder or a writable folder, each whole, with its links resolved. A folder below them is refused: the sandbox could swap it for a link to `/` between the check and the container's start. Mount the project and use the path inside it.
- No privileged containers, devices, host namespaces (network, processes, IPC, UTS, users, cgroups), other runtimes, cgroup parents, or changes to the paths Docker hides. Capabilities may be added only from Docker's defaults and `NET_ADMIN`, `SYS_PTRACE`, `SYS_NICE` and `IPC_LOCK`, and `MKNOD` is always dropped: a device file a container leaves in the project would open your disks to the sandbox. Security options are refused but `no-new-privileges`, and so are volume drivers and driver options, which can mount any folder of the host. A build through the classic API may not use the host's network or a container's, nor choose its cgroup; BuildKit is below.
- Containers, volumes and networks made through the socket wear the label `rustyshell.workspace` with the workspace's number. The sandbox can inspect, enter, change, connect or remove only those, and lists and prunes show only them, so your own containers, which may mount anything, stay out of reach. A named volume that does not exist yet is made with the label. Images are shared with your Docker.
- Plugins, swarm, services, secrets and everything else not listed are refused.
- Field names are compared as the daemon compares them, ignoring case, a request that names a field twice is refused, and a checked body goes on exactly as it was checked. Each connection carries one request.

Docker applies only at the `sandbox` level, as containers have network: an `offline` workspace keeps it off. Turning Docker off, or taking a folder back from containers, applies to the next Docker request of running terminals; a folder taken back stays writable to them until they restart, and new terminals get what is added. The proxy runs only while the workspace has terminals: its first one starts it and its last one stops it, and git reading the workspace in the background does without.

Limits worth knowing:

- `sandbox` can reach services on `localhost` and your local network. A service there that runs what it is told, such as a debugger port (`node --inspect`, a browser's remote debugging), a container daemon on TCP or a notebook server without a token, is a way out of the sandbox. Use `offline` where that matters.
- Sandboxes share the kernel, so a kernel bug can break out of them.
- With Docker on, BuildKit's own channel (`/grpc`, which `docker build` uses) passes unchecked, so whether a build step may use the host's network is up to the daemon. A step there reaches what the sandbox cannot, such as the display's abstract sockets. To refuse it, set `"builder": {"entitlements": {"network-host": false}}` in `/etc/docker/daemon.json`.
- With Docker on, containers run as root under your daemon. Files they write in the project can belong to root, setuid ones included, so review them before running them outside. A container can publish ports on the host, and an image the sandbox builds or tags is in your own Docker's list, under any name.
- Whatever is in the project folder is exposed to the terminals there, including secrets, and they can change it. Review what an agent leaves before running it outside.
- A folder that contains your home cannot be isolated, and neither can one that overlaps the settings folder (`state.json` and the private homes) or overlaps a home folder whose files run outside, such as `.config`, `.local`, `.ssh`, `.gnupg`, `.cargo`, `.rustup`, `.claude`, `bin`, `go/bin`, browser profiles and the folders of version managers and editors, or the folder of the session's sockets (`$XDG_RUNTIME_DIR`). Other folders on your `PATH` or read by your shells are not known to rustyshell, so do not make them projects.
- Programs outside the sandbox read the private home's keys without following links and only as small regular files, so a sandbox cannot point them at your real files or make them wait forever.
- The values of a workspace's variables reach `bwrap` through the environment and a descriptor, not its command line, which every user of the computer can read.
- Isolation needs `bwrap`. `sandbox` also needs Landlock scopes, from Linux 6.12. Windows has no isolation yet, so it offers only `full`.

## Design

- `alacritty_terminal` parses output, keeps the screen and history, and owns the PTY (ConPTY on Windows).
- `iced` draws the window with its CPU renderer, `tiny-skia`. The GPU renderer was dropped after measuring it: more than five times the memory, with no throughput gain on the test machine.
- `src/terminal/frame.rs` reduces the grid to styled runs, and `src/terminal/raster.rs` turns them into pixels on a whole-pixel grid. Glyphs are rasterized once into color-free masks, and each screen row is an image keyed by its content, so an unchanged or scrolled row costs nothing. Text drawn through the toolkit took 150 ms or more for a new screen, as its glyph cache depends on color and subpixel position.
- The CPU renderer redraws every filled shape that touches a changed area in full, however small the change. So nothing is drawn under the terminal's rows: the window's color is the one the renderer clears with, the terminal's pane is only an edge of small pieces, the margin around the rows is images, and icons are drawn once and kept, as a shape drawn anew counts as changed. A frame of a scrolling full-screen program took about a third of the processor time after this.
- Programs cannot reach the clipboard through OSC 52, and pasted text cannot end bracketed paste.
- Only `http` and `https` links leave the terminal, and they go to the system browser.
- Terminal output stays in memory and is never written to disk.
- Hidden terminals do not wake the window. They report activity on their own.
- The interface uses a One Dark palette with one blue accent, cards on a dark background, a proportional font for the interface and a monospace one for terminals and files. Marks of state are filled and colored: a dot blinks yellow for a working terminal, stays yellow for one done with output you have not seen, is green for one that is done and blinks blue for one whose Claude Code asks you something, and a shield wears the color of the isolation level. What can be pressed is a line icon.

`src/app/ui_tests.rs` runs real input events through the widgets without a window. On Windows the tests need Git for Windows, whose `sh` stands in for `/bin/sh`, and run one at a time (`cargo test -- --test-threads=1`): many of its shells starting at once in consoles of their own sometimes print nothing.

## License

MIT, see `LICENSE`. The licenses of the crates rustyshell is built from are in `THIRD_PARTY_LICENSES.txt`; after changing dependencies, regenerate it with `scripts/third-party-licenses.sh` (needs `cargo install cargo-about --locked --features cli`). `vendor/iced_tiny_skia` is a patched copy of iced's renderer under its own MIT license, see `vendor/README.md`.
