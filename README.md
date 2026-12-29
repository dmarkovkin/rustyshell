# rustyshell

rustyshell is a terminal for Linux and Windows that keeps your projects side by side. Each project gets its own workspace with its terminals, a file viewer and git tools, and can run in a sandbox. It is handy for working with several AI coding agents at once: you can see which ones are busy, which are done and which are waiting for you.

> **Warranty:** none. **Support:** best effort, where "best" is doing a lot of the work. **Roadmap:** whatever annoys me next. This is a personal tool that happens to be public.

## Features

- Workspaces with several terminals, one per project folder
- One list of all terminals that shows what each is doing
- Sandboxes that limit a project to its own folder, with or without network
- A file tree with previews of code, Markdown and images
- Git history, commit, pull, push and branches
- SSH bookmarks
- One search for saved commands, open terminals and actions
- Dark and light themes
- Links that let terminals, and the agents in them, talk to each other
- Claude Code usage limits at a glance

## Install

Download the latest build from the [Releases](https://github.com/dmarkovkin/rustyshell/releases) page.

**Linux (x86_64).** Unpack the `.tar.gz` and run `./install.sh`. It installs rustyshell to `~/.local/bin` and adds it to the application menu. Install `bubblewrap` to use sandboxes and `git` to use the git tools.

**Windows (x86_64).** Unpack the `.zip` and run `rustyshell.exe`. The git tools use [Git for Windows](https://git-scm.com/download/win).

Packages of versions after 0.2.4 are signed by CI. To check that one was built from this repository, run `gh attestation verify <package> --repo dmarkovkin/rustyshell` with the [GitHub CLI](https://cli.github.com).

**From source.** With a stable Rust toolchain:

```sh
cargo build --release
scripts/install.sh      # Linux: install for the current user
```

To open a specific program instead of your shell, use `rustyshell -e vim`.

## Getting started

1. Click `+` next to **Workspaces** and choose a project folder.
2. Choose an isolation level. `Sandbox` is selected by default where sandboxes are available.
3. Open more terminals with Ctrl+Shift+T or the `+` at the left of the top bar. The arrow beside it opens one with another shell. On Windows, the shield beside a shell opens it [as administrator](#administrator-terminals). Then show the project's files with Ctrl+Shift+E.

Your workspaces and settings are saved between launches. Terminals keep running while you work in another workspace, and end when you quit.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+Shift+T / Ctrl+Shift+W | Open / close a terminal |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous terminal of the workspace |
| Ctrl+Shift+PageDown / PageUp | Next / previous workspace |
| Ctrl+Shift+E | Show or hide the file panel, on SSH bookmarks with the server's files |
| Ctrl+Shift+F | Search in the open file |
| Ctrl+Shift+P | Search commands, terminals and actions |
| Ctrl+Shift+C, Ctrl+Insert | Copy |
| Ctrl+V, Ctrl+Shift+V, Shift+Insert | Paste |
| Shift+Enter, Ctrl+Enter | Start a new line without running the command |
| Ctrl+Shift+Plus / Minus / 0 | Larger / smaller / default text size |
| Shift+PageUp / PageDown | Scroll through the terminal history |

## Mouse

- Drag to select text. Double-click selects a word, triple-click a line.
- Hold Shift to select text in programs that handle the mouse themselves, such as `vim` or `mc`.
- Ctrl+click a web link to open it in your browser. Hold Ctrl over a link to see its address.
- Ctrl+click a file path, such as `src/main.rs:42`, to open that file in the file panel at that line. The path can start in the terminal's current folder or in the workspace, and the name alone is enough if only one file has it. Only files inside the workspace open. In an SSH terminal, paths don't open.
- Drag the edges of the sidebar and the file panel to resize them. Double-click an edge to restore the default width.

## Workspaces and terminals

The sidebar lists every open terminal under its workspace. Click one to switch to it. A colored shield at the end of a workspace's line marks one that runs in a sandbox. Point at a line to see its buttons: `+` opens another terminal in the workspace, the chain links a terminal with others. The arrow at the start of a workspace's line folds its terminals.

Each workspace has a colored tile with letters from its name, which also shows in the top bar and in the search window. Right-click a workspace to change the color or the letters, rename it, move it to a group or change its isolation level. A workspace that has no open terminals and wasn't opened for a week is dimmed, but keeps its place.

To make a group, right-click a workspace and choose **Move to group → New group…**. Groups come first, and the workspaces outside them follow under **Ungrouped**. Click a group's name to fold it. A folded group shows an amber mark when a terminal in it waits for your answer. Right-click a group to rename, move or remove it; its workspaces stay in the list. SSH bookmarks have a list of their own and don't go into groups.

Double-click a workspace, group, terminal or SSH bookmark to rename it. Hold Shift and drag to reorder workspaces and bookmarks or to move a workspace to another group. Dropped on a group's name it goes to the end of the group, and on **Ungrouped** it leaves its group. If every workspace is in a group, use the **Workspaces** title instead. You can leave empty slots between workspaces; the `−` on an empty slot removes it.

A terminal without a name of its own is called by what goes on there: the title its program sets, or the command that runs. After a command that took a while its name stays, dimmed, until the next one.

The mark next to a terminal shows its status:

| Mark | Meaning |
| --- | --- |
| Blue arc | Working, with the time it has taken so far |
| Amber question mark | Claude Code is waiting for your answer |
| Green dot | Finished, with output you haven't seen |
| Gray ring | Idle |

Terminals that wait for your answer in the background are also pointed out at the top of the sidebar.

## Files

The file panel shows the project's folder tree and a read-only preview of code, Markdown, plain text and images. Very large text files open quickly too, as they are read from disk while you scroll.

The buttons below the tree open the selected folder in your file manager or code editor. VS Code is the default editor, and you can add others in Settings. The arrow next to a selected file opens it in its default application. Programs and scripts are run from a terminal instead, so that a file from a sandboxed project can't start outside its sandbox by accident.

## Git

If the workspace is a git repository, the sidebar shows its branch, the number of changed files, and how many commits it is ahead or behind. The file panel lists the **Changes** with their diffs and shows the **History** as a graph. The button at the bottom of the panel commits. The top bar always shows the branch, which you click to switch or create one, and the buttons for pull and push with the number of commits that wait. A push asks first, and tells how many commits go where.

In the commit window you choose which files to include. Git commands run in a new terminal, so you can see their output and answer their prompts. They use the workspace's isolation level.

Sandboxes are separated from your own SSH keys. To use git over SSH in a sandbox, click the key icon below the changes to create or import a key. Any program in the sandbox can read it, so a read-only deploy key is the safest choice.

## Administrator terminals

On Windows, click the arrow beside `+` in the top bar, then the shield beside a shell. rustyshell starts it with `sudo`, for example `sudo powershell`, and marks the terminal with the same shield.

You need Windows 11 24H2 or newer, and Windows asks you to confirm. `sudo` is off in Windows at first: turn on **Enable sudo** in the settings for developers and choose **Inline**. rustyshell offers to open that page.

The shields show only in workspaces with the `Full` isolation level, as an administrator could leave any sandbox.

## SSH

Click `+` next to **SSH** to save a server as `host`, `user@host` or `user@host:port`. You can pick a key from `~/.ssh` or from another folder. Click the bookmark to connect in a new terminal. Connections use your system's `ssh`, and you type passwords directly into it.

Hosts from your `~/.ssh/config` that have no bookmark yet are listed in the same form. Click one to use it.

To change the address, the user or the key later, right-click the bookmark and choose **Edit connection…**. Terminals that are open stay connected as they are. New ones, **Reconnect** and the file panel use the new settings.

If the connection fails or breaks, the terminal stays open with what it showed. Click **Reconnect** in the top bar to connect again in the same place.

**Files.** Press Ctrl+Shift+E, or click the panel icon in the top bar, to see the server's files next to the terminal. Click a file to preview it, up to 8 MB. Click the path to type another one. The arrows above the preview download the selected file or folder and upload files or folders to the selected one. The line at the bottom shows the progress, and rustyshell asks before it replaces anything. Links inside a folder are skipped.

The panel can't ask for a password. It signs in with a connection of its own, so files don't slow down what you type in the terminal. That needs a key without a passphrase or one held by `ssh-agent`. On Linux, if the server doesn't let it in that way, it uses the connection of a terminal that is already signed in, so connect there first.

The plug icons at the top of the panel are **Reconnect** and **Disconnect**. Disconnecting also stops the copying of files. The panel then stays disconnected until you click **Connect**, and opens the same folder again. Terminals stay connected.

If your key has a passphrase on Windows, the panel offers to give it to `ssh-agent`, which is part of Windows. The first time, click **Turn on ssh-agent** and allow it as an administrator. Then click **Add** and type the passphrase in the terminal that opens. The files show right after that. Windows keeps the key for your account, also after a restart. To remove it, run `ssh-add -d` with the path of the key.

**Ports.** The two arrows in the top bar open the list of forwarded ports, which is saved with the bookmark:

| Kind | Example | What it does |
| --- | --- | --- |
| `-L` | `8080:80` | `localhost:8080` on your computer leads to port 80 of the server |
| `-L` | `5432:db.internal:5432` | The same for another machine the server can reach |
| `-R` | `9000:3000` | Port 9000 of the server leads to port 3000 of your computer |
| `-D` | `1080` | A SOCKS proxy that goes out from the server |

For an open `-L` port, the icon beside it opens the address in your browser. The bookmark's right-click menu has the same link. On Linux, a new port opens at once in a connected terminal. On Windows, it opens with the next connection.

If your `~/.ssh/config` sets `ControlMaster`, `ControlPath` or `ControlPersist`, rustyshell leaves shared connections to those settings, and new ports open with the next connection.

## Search and saved commands

Press Ctrl+Shift+P, or click the magnifier in the top bar, and start typing. The list shows your saved commands, your other terminals and what you can do, such as opening a terminal or showing the changes. Choose with the arrow keys and press Enter.

Enter pastes a saved command into the terminal, where you can edit it before running. Ctrl+Enter pastes and runs it right away. To save a command, click **New command** and give it a short alias to find it by. The pencil on a command's line changes it.

## Environment variables

The sliders icon in the top bar opens the variables of the current workspace:

| Form | Meaning |
| --- | --- |
| `NAME=value` | Saves the value as plain text in the settings file |
| `NAME=$VAR` | Takes the value from the environment rustyshell was started in |
| `NAME=$$text` | Sets the literal text `$text` |

Changes apply to new terminals. A sandbox receives only the variables listed here and a few basics such as `HOME` and `PATH`. Programs in the sandbox can read all of them.

## Sandboxes

Each workspace has an isolation level. To change it, click the level in the top bar, or right-click the workspace and choose **Isolation level**. This closes its terminals, so rustyshell asks first when any are open.

| Level | What its terminals can access |
| --- | --- |
| `Full` | Everything your user account can |
| `Sandbox` | The project folder, a separate home folder, system files (read-only) and the network |
| `Offline` | The same as `Sandbox`, without the network |

All `Sandbox` workspaces share one home folder, so you sign in to your tools once. This also means they can affect each other through it. Use `Offline` for projects you don't trust: each one gets a home folder of its own.

**Requirements.** On Linux, sandboxes need `bubblewrap`, and the `Sandbox` level needs kernel 6.12 or newer. On Windows, they need a version with support for Microsoft Execution Containers. If a sandbox can't start, rustyshell shows the reason and leaves the terminal closed.

### Giving a sandbox more access

Choose `access…` in the same menu to set what a workspace can reach:

- **Writable folders**: folders outside the project that the sandbox can change.
- **Docker** (Linux, `Sandbox` level): a filtered connection to your Docker. Containers can mount only the project and the writable folders, and the sandbox can manage only the containers it created.
- **Local network** and **Localhost** (Windows): access to other machines on your network and to servers on your computer. Both are off by default.
- **Blocked addresses** (Windows): addresses and ports the sandbox can't connect to, such as `10.0.0.0/8` or `tcp:25`.

To let every sandbox use tools from your home folder, add their folders under **Sandboxes** in Settings. Keep folders with passwords or tokens out of this list.

### What to keep in mind

- Programs in a sandbox can read and change everything in the project folder, including any secrets there. Review their changes before running the code outside the sandbox.
- On Linux, the `Sandbox` level can reach services on `localhost` and your local network. A service that runs commands on request, such as a debugger port, is a way out of the sandbox. Use `Offline` if this matters.
- Docker containers can create files in the project that belong to root. `docker build` uses a BuildKit channel that passes through unfiltered, and a build step may be able to use the host's network. To prevent that, set `"builder": {"entitlements": {"network-host": false}}` in `/etc/docker/daemon.json`.
- Sandboxes share the system kernel with the rest of your computer, so a kernel vulnerability could let a program escape.

## Linked terminals

Links let programs in different terminals work together, for example two AI agents. Click the chain icon on a terminal's line, choose the terminals to link, and decide whether they can read this terminal's screen and type into it. Typing can be allowed, or require your approval each time. Linked terminals show a chain in the same color.

Programs in linked terminals use the `rustyshell-link` command, with terminal names as addresses:

```sh
rustyshell-link list                           # linked terminals and their permissions
rustyshell-link read server -n 200             # read the screen and 200 lines of history
rustyshell-link send server "df -h" --enter    # type a command and run it
rustyshell-link wait server                    # wait until the terminal is idle
rustyshell-link msg agent-2 "Logs are ready"   # send a message
rustyshell-link inbox                          # read received messages
```

A link between a sandbox and a terminal outside it gives programs in the sandbox a way to reach out. The link window warns you about such links.

## Claude Code

Turn on the usage limits under **Claude Code** in Settings to see how much of your five-hour and weekly subscription limits is used at the bottom of the sidebar. Point at it for the time until they reset and how full the context of the current session is. Terminals are also pointed out when Claude Code needs your answer.

To do this, rustyshell adds a status line command and hooks to Claude Code's settings, including those in the sandboxes. Your own hooks stay in place. If you already have a custom status line, it is kept and usage is not shown. Turning the option off removes what was added.

## Settings

Click the gear at the bottom of the sidebar to open the settings: the appearance, the shell, sandboxes, code editors and Claude Code. The version of rustyshell you are running is shown there too.

Under **Appearance** you choose the theme: Graphite, One Dark, Light, or the one your desktop uses. You can also set your own **Background** and **Text color** with sliders or a code such as `#1d2025`. They apply to the whole window, the other shades follow them, and each theme keeps its own. Terminals change with it. Programs that are already running may keep the colors they picked for the previous theme until you restart them, and some, such as Claude Code, have a theme setting of their own.

On Windows, the cup icon next to the gear keeps the computer awake and the screen unlocked during long tasks.

Settings are stored in `~/.config/rustyshell` on Linux and `%APPDATA%\rustyshell` on Windows. To keep them elsewhere, set `RUSTYSHELL_DATA` to an existing folder. `RUSTYSHELL_SANDBOXES` does the same for the sandboxes' home folders.

## Development

```sh
cargo run --release
cargo test                          # Linux
cargo test -- --test-threads=1      # Windows, needs Git for Windows
scripts/package-linux.sh            # build the Linux package
scripts/third-party-licenses.sh     # update the license list after changing the version or dependencies
```

The license script needs `cargo-about`: `cargo install cargo-about --locked --features cli`.

CI checks every push and pull request on Linux and Windows. To publish a release, set the version in `Cargo.toml`, update the license list, commit and push. Once CI on `main` is green for that commit, push a matching tag. The release then gets the Linux and Windows packages that CI has already built and tested:

```sh
git tag v1.2.3
git push origin v1.2.3
```

## License

rustyshell is available under the [MIT License](LICENSE). The licenses of its dependencies are listed in [THIRD_PARTY_LICENSES.txt](THIRD_PARTY_LICENSES.txt).
