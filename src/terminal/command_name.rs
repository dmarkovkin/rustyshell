//! What a running program is called in the list of terminals: as the user would have typed it,
//! without the folders it lies in or the interpreter that runs it.

use super::jobs::{is_command_shell, is_shell, program_name};

/// Programs that run others, which are the ones to name.
const INTERPRETERS: [&str; 6] = ["node", "python", "python3", "ruby", "perl", "php"];
/// Endings of a program's file that nobody types.
const ENDINGS: [&str; 9] = [".exe", ".cmd", ".bat", ".ps1", ".js", ".mjs", ".cjs", ".py", "-cli"];
/// Programs that only stand between a terminal and its shell.
const LAUNCHERS: [&str; 4] = ["bwrap", "rustyshell", "conhost", "openconsole"];

/// The name of the program started with `arguments`, or `None` for a shell at its prompt and
/// for what only starts one.
pub fn command_name(arguments: &[String]) -> Option<String> {
    let program = arguments.first()?;
    let name = program_name(program);
    let name = name.trim_start_matches('-');
    if name.is_empty() || LAUNCHERS.contains(&name) || is_idle_shell(arguments) {
        return None;
    }
    if is_command_shell(arguments) && let Some(command) = shell_command(arguments) {
        return typed_name(&command);
    }
    let rest = &arguments[1..];
    let scripted = INTERPRETERS.contains(&name) || is_shell(name);
    if let Some(script) = rest.first().filter(|script| scripted && is_absolute(script)) {
        return Some(line(&script_name(script), &rest[1..]));
    }
    Some(line(short(program), rest))
}

/// The name of a command as it was typed, such as `.\build.cmd  all`.
pub fn typed_name(command: &str) -> Option<String> {
    let command = command.trim();
    // `cmd` puts another pair of quotes around the whole.
    let command = if command.starts_with("\"\"") { command[1..].trim_end_matches('"') } else { command };
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => command.split_once(char::is_whitespace).unwrap_or((command, "")),
    };
    let rest: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
    (!program.is_empty()).then(|| line(short(program), &rest))
}

/// Whether `arguments` start a shell that reads what is typed, and not a script or a command.
pub fn is_idle_shell(arguments: &[String]) -> bool {
    let Some((program, rest)) = arguments.split_first() else { return false };
    let name = program_name(program);
    let name = name.trim_start_matches('-');
    if ["cmd", "powershell", "pwsh"].contains(&name) {
        return !is_command_shell(arguments) || rest.iter().any(|word| word.eq_ignore_ascii_case("-noexit"));
    }
    is_shell(name) && !is_command_shell(arguments) && (rest.iter().any(|word| word == "-i") || rest.iter().all(|word| word.starts_with('-')))
}

/// What a shell was told to run: all after `-c`, `/c` and the like.
fn shell_command(arguments: &[String]) -> Option<String> {
    let option = |word: &String| {
        let word = word.to_ascii_lowercase();
        word == "/c" || word.starts_with("-c") || word.starts_with("-f") || (word.starts_with('-') && !word.starts_with("--") && word.ends_with('c'))
    };
    let at = arguments.iter().skip(1).position(option)? + 2;
    // A shell takes more options after `-c`, and other words after the command.
    let words: Vec<&str> = arguments.get(at..)?.iter().map(String::as_str).skip_while(|word| word.starts_with('-')).collect();
    let windows = ["cmd", "powershell", "pwsh"].contains(&program_name(&arguments[0]).as_str());
    let command = if windows { words.join(" ") } else { (*words.first()?).to_owned() };
    (!command.trim().is_empty()).then_some(command)
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || path.get(1..3).is_some_and(|start| start == ":\\" || start == ":/")
}

/// A program without its folder and ending. Only a path or a file of Windows has them cut, as
/// a name such as `build.py` typed by itself is one the user knows.
fn short(program: &str) -> &str {
    let name = program.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(program);
    ENDINGS[..4].iter().find_map(|ending| cut(name, ending)).unwrap_or(name)
}

fn cut<'a>(name: &'a str, ending: &str) -> Option<&'a str> {
    let at = name.len().checked_sub(ending.len()).filter(|at| *at > 0)?;
    name.get(at..).is_some_and(|end| end.eq_ignore_ascii_case(ending)).then(|| &name[..at])
}

/// The name of an installed script: `npm` for `…/node_modules/npm/bin/npm-cli.js`.
fn script_name(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let file = parts.last().copied().unwrap_or(path);
    let name = ENDINGS.iter().fold(file, |name, ending| cut(name, ending).unwrap_or(name));
    if !["cli", "index", "main", "bin"].contains(&name) {
        return name.to_owned();
    }
    // The package names a file that is called the same in every one.
    let package = parts.iter().rposition(|part| *part == "node_modules").and_then(|at| {
        let package = parts.get(at + 1)?;
        if package.starts_with('@') { parts.get(at + 2) } else { Some(package) }
    });
    package.map_or_else(|| file.to_owned(), |package| (*package).to_owned())
}

fn line(program: &str, rest: &[String]) -> String {
    std::iter::once(program).chain(rest.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split('|').map(str::to_owned).collect()
    }

    #[test]
    fn a_program_is_named_as_it_was_typed() {
        let cases = [
            ("cargo|test|--locked", "cargo test --locked"),
            ("/usr/bin/htop", "htop"),
            (r"C:\WINDOWS\system32\PING.EXE|-n|4|localhost", "PING -n 4 localhost"),
            (r"C:\Program Files\nodejs\node.exe|C:\Program Files\nodejs\node_modules\npm\bin\npm-cli.js|run|dev", "npm run dev"),
            ("node|/usr/lib/node_modules/@scope/tool/dist/cli.js|watch", "tool watch"),
            ("/usr/bin/python3|/usr/bin/meson|compile", "meson compile"),
            ("node|src/index.js", "node src/index.js"),
            ("python|-m|http.server", "python -m http.server"),
            ("bash|./build.sh|all", "bash ./build.sh all"),
            ("/bin/bash|/work/build.sh", "build.sh"),
            ("sh|-c|cargo build && cargo test", "cargo build && cargo test"),
            ("bash|-c|-l|make all|bash", "make all"),
            (r#"C:\WINDOWS\system32\cmd.exe|/c|"C:\Temp\my work.cmd" one"#, "my work one"),
            (r#"cmd.exe|/d|/s|/c|""C:\Temp\build.cmd" one""#, "build one"),
            ("powershell.exe|-NoProfile|-Command|Get-Date", "Get-Date"),
            (r"powershell|-File|C:\work\build.ps1|-Fast", "build -Fast"),
        ];
        for (arguments, name) in cases {
            assert_eq!(command_name(&words(arguments)).as_deref(), Some(name), "{arguments}");
        }
    }

    #[test]
    fn a_shell_at_its_prompt_and_a_launcher_have_no_name() {
        for idle in ["-zsh", "/usr/bin/fish", r"C:\Git\bin\bash.exe|--login|-i", "bash|--rcfile|x|-i", "cmd.exe", "cmd.exe|/k|x", "powershell.exe|-NoLogo", "pwsh|-NoExit|-Command|x", "bwrap|--bind|/|/", ""] {
            assert_eq!(command_name(&words(idle)), None, "{idle}");
        }
        assert_eq!(command_name(&[]), None);
    }

    #[test]
    fn what_cmd_puts_into_the_title_becomes_a_name() {
        assert_eq!(typed_name("ping  -n 4 localhost").as_deref(), Some("ping -n 4 localhost"));
        assert_eq!(typed_name(r".\build.cmd  one").as_deref(), Some("build one"));
        assert_eq!(typed_name(r#""C:\Program Files\x\tool.exe"  go"#).as_deref(), Some("tool go"));
        assert_eq!(typed_name("  "), None);
    }
}
