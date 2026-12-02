//! `manny update` and `manny setup`: the commands that update manny and wire
//! it into a shell.
//!
//! Like every other answer they are only printed. Nothing on the machine
//! changes until the person runs them, and with the shell setup they arrive
//! the way a suggested command does: in history, or on the prompt.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

/// Where the source was when this binary was built.
const BUILT_FROM: &str = env!("CARGO_MANIFEST_DIR");

/// Installs the latest manny on a machine with no copy of the source.
pub const INSTALL: &str = concat!("cargo install --locked --git ", env!("CARGO_PKG_REPOSITORY"));

/// A word the shell reads back as exactly `text`.
fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-./:@%+=,".contains(&byte));
    if plain {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// A path as a shell word, with the home folder written as `~` when the rest
/// needs no quoting.
fn shell_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home).ok().and_then(Path::to_str) {
        Some("") => "~".to_string(),
        Some(rest) if quote(rest) == rest => format!("~/{rest}"),
        _ => quote(&path.to_string_lossy()),
    }
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// The command that brings this copy of manny up to date.
pub fn update_command() -> String {
    let source = Path::new(BUILT_FROM);
    update_command_for(source, source.join(".git").exists(), home_dir().as_deref())
}

fn update_command_for(source: &Path, is_clone: bool, home: Option<&Path>) -> String {
    // `cargo install --git` builds in a checkout that cargo keeps for itself,
    // which is not a place to pull into: installing from the repository again
    // is how that copy is updated. The same goes for a clone deleted since.
    let cargos_own = source.to_string_lossy().contains("/git/checkouts/");
    if !is_clone || cargos_own {
        return INSTALL.to_string();
    }
    let dir = match home {
        Some(home) => shell_path(source, home),
        None => quote(&source.to_string_lossy()),
    };
    format!("git -C {dir} pull --ff-only && cargo install --locked --path {dir}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

impl Shell {
    /// From a name, a path, or what `ps` shows for a login shell (`-bash`).
    pub fn from_name(name: &str) -> Option<Shell> {
        match name.trim().rsplit('/').next()?.trim_start_matches('-') {
            "bash" => Some(Shell::Bash),
            "zsh" => Some(Shell::Zsh),
            "fish" => Some(Shell::Fish),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Shell::Bash => "bash",
            Shell::Zsh => "zsh",
            Shell::Fish => "fish",
        }
    }

    /// The line in the startup file that loads manny's shell setup.
    fn init_line(self) -> &'static str {
        match self {
            Shell::Bash => r#"eval "$(manny --shell-init bash)""#,
            Shell::Zsh => r#"eval "$(manny --shell-init zsh)""#,
            Shell::Fish => "manny --shell-init fish | source",
        }
    }
}

/// The shell manny was started from. That is not always the login shell
/// SHELL names: bash started from a terminal whose login shell is zsh, say.
pub fn detect_shell() -> Option<Shell> {
    parent_process_name()
        .as_deref()
        .and_then(Shell::from_name)
        .or_else(|| env::var("SHELL").ok().as_deref().and_then(Shell::from_name))
}

#[cfg(unix)]
fn parent_process_name() -> Option<String> {
    // SAFETY: getppid cannot fail and touches no memory.
    let parent = unsafe { libc::getppid() };
    if let Ok(name) = fs::read_to_string(format!("/proc/{parent}/comm")) {
        return Some(name);
    }
    let output = Command::new("ps").args(["-o", "comm=", "-p", &parent.to_string()]).output().ok()?;
    String::from_utf8(output.stdout).ok()
}

/// Windows has its own way to find the shell: `windows::shell_name`.
#[cfg(not(unix))]
fn parent_process_name() -> Option<String> {
    None
}

/// What `manny setup` looks at. All of it is read, none of it written.
#[derive(Debug)]
pub struct Machine {
    pub shell: Shell,
    pub home: PathBuf,
    /// The startup file every interactive shell of this kind reads, and its
    /// text when the file exists.
    pub rc_file: PathBuf,
    pub rc_text: Option<String>,
    /// The folder `rc_file` belongs in is there. fish keeps its startup file
    /// in a folder of its own, which a new machine may not have yet.
    pub rc_dir_exists: bool,
    /// bash only: the file a login shell reads instead of `rc_file`.
    pub login_file: Option<PathBuf>,
    pub login_text: Option<String>,
    /// A `manny` is on PATH, which the startup line relies on.
    pub on_path: bool,
    /// The folder this manny runs from.
    pub bin_dir: Option<PathBuf>,
    /// The environment variable holding an API key, if one does.
    pub key_in_env: Option<&'static str>,
    pub key_in_config: bool,
    pub config_file: PathBuf,
}

/// Looks at this machine. None when there is no home folder to look in.
pub fn look(
    shell: Shell,
    config_file: Option<PathBuf>,
    key_in_env: Option<&'static str>,
    key_in_config: bool,
) -> Option<Machine> {
    let home = home_dir()?;
    let set = |name: &str| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let rc_file = match shell {
        Shell::Bash => home.join(".bashrc"),
        Shell::Zsh => set("ZDOTDIR").unwrap_or_else(|| home.clone()).join(".zshrc"),
        Shell::Fish => set("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("fish/config.fish"),
    };
    // A login bash reads the first of these that exists, and only that one.
    let login_file = (shell == Shell::Bash).then(|| {
        let candidates = [".bash_profile", ".bash_login", ".profile"].map(|name| home.join(name));
        candidates.iter().find(|file| file.is_file()).unwrap_or(&candidates[0]).clone()
    });
    Some(Machine {
        shell,
        rc_text: fs::read_to_string(&rc_file).ok(),
        rc_dir_exists: rc_file.parent().is_some_and(Path::is_dir),
        rc_file,
        login_text: login_file.as_ref().and_then(|file| fs::read_to_string(file).ok()),
        login_file,
        on_path: env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.join("manny").is_file() || dir.join("manny.exe").is_file()),
        bin_dir: env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)),
        key_in_env,
        key_in_config,
        config_file: config_file?,
        home,
    })
}

#[derive(Debug, PartialEq)]
pub struct Step {
    /// What the command does, as a sentence.
    pub about: String,
    pub command: String,
}

#[derive(Debug, PartialEq)]
pub struct Plan {
    /// One line per thing checked: whether it is in place, and what was found.
    pub checks: Vec<(bool, String)>,
    /// The commands that put the rest in place, in the order to run them.
    pub steps: Vec<Step>,
}

/// True when a line of `text` that is not a comment contains `needle`.
fn mentions(text: Option<&str>, needle: &str) -> bool {
    text.is_some_and(|text| text.lines().any(|line| !line.trim_start().starts_with('#') && line.contains(needle)))
}

/// The startup line that puts `dir` on PATH. None for a folder whose name
/// cannot sit inside double quotes as it is.
fn path_line(shell: Shell, dir: &Path, home: &Path) -> Option<String> {
    if shell == Shell::Fish {
        return Some(format!("fish_add_path {}", shell_path(dir, home)));
    }
    let dir = match dir.strip_prefix(home).ok().and_then(Path::to_str) {
        Some(rest) if !rest.is_empty() => format!("$HOME/{rest}"),
        _ => dir.to_str()?.to_string(),
    };
    let rest = dir.strip_prefix("$HOME").unwrap_or(&dir);
    (!rest.contains(['"', '$', '`', '\\', ':'])).then(|| format!("export PATH=\"{dir}:$PATH\""))
}

/// The command that appends `lines` to `file`, whose text so far is `text`.
fn append(lines: &[String], file: &Path, text: Option<&str>, make_dir: bool, home: &Path) -> String {
    let mut words: Vec<String> = Vec::new();
    // A last line that lacks its newline would swallow the first line added.
    if text.is_some_and(|text| !text.is_empty() && !text.ends_with('\n')) {
        words.push("''".to_string());
    }
    words.extend(lines.iter().map(|line| quote(line)));
    let mut command = format!("printf '%s\\n' {} >> {}", words.join(" "), shell_path(file, home));
    if let Some(dir) = file.parent().filter(|_| make_dir) {
        command = format!("mkdir -p {} && {command}", shell_path(dir, home));
    }
    command
}

/// The command that asks for the API key and saves it in the config file.
/// The file is made private before the key goes in, and the key is read
/// without echo, so it reaches neither the screen nor the shell's history.
fn key_command(shell: Shell, config: &Path, home: &Path) -> String {
    let file = shell_path(config, home);
    let dir = shell_path(config.parent().unwrap_or(config), home);
    let name = quote(&config.file_name().unwrap_or_default().to_string_lossy());
    let prompt = "Anthropic API key: ";
    // bash and zsh do it in a subshell, which keeps the `cd` and the key to
    // itself. fish has no subshell, so it stays where it is and spells the
    // file out, with the key in a variable that ends with the block.
    let posix = |read: &str| {
        format!(
            "(mkdir -p {dir} && cd {dir} && touch {name} && chmod 600 {name} && {read} && echo && \
printf 'api_key = %s\\n' \"$key\" >> {name})"
        )
    };
    match shell {
        Shell::Bash => posix(&format!("read -rsp '{prompt}' key")),
        Shell::Zsh => posix(&format!("read -rs 'key?{prompt}'")),
        Shell::Fish => format!(
            "begin; mkdir -p {dir} && touch {file} && chmod 600 {file} && read -s -l -P '{prompt}' key && \
printf 'api_key = %s\\n' $key >> {file}; end"
        ),
    }
}

/// Works out what is in place on `machine` and what still has to be added.
pub fn plan(machine: &Machine) -> Plan {
    let home = machine.home.as_path();
    let shell = machine.shell;
    let rc = shell_path(&machine.rc_file, home);
    let rc_text = machine.rc_text.as_deref();
    let mut checks: Vec<(bool, String)> = Vec::new();
    let mut appends: Vec<String> = Vec::new();

    let loads = mentions(rc_text, "manny --shell-init");
    let mut rc_lines: Vec<String> = Vec::new();
    if machine.on_path {
        checks.push((true, "manny is on your PATH".to_string()));
    } else {
        let line = machine.bin_dir.as_deref().and_then(|dir| path_line(shell, dir, home));
        match line {
            Some(line) if mentions(rc_text, &line) => {
                checks.push((true, format!("{rc} puts manny on your PATH, from the next terminal you open")));
            }
            // Added with the line that loads manny, so that it comes first.
            Some(line) if !loads => {
                checks.push((false, "manny is not on your PATH".to_string()));
                rc_lines.push(line);
            }
            Some(line) => checks.push((
                false,
                format!("manny is not on your PATH. Put this in {rc}, above the line that loads manny: {line}"),
            )),
            None => checks.push((false, "manny is not on your PATH".to_string())),
        }
    }
    if loads {
        checks.push((true, format!("{rc} loads manny")));
    } else {
        checks.push((false, format!("{rc} does not load manny yet")));
        rc_lines.push(shell.init_line().to_string());
    }
    if !rc_lines.is_empty() {
        appends.push(append(&rc_lines, &machine.rc_file, rc_text, !machine.rc_dir_exists, home));
    }

    if let Some(login) = &machine.login_file {
        let name = shell_path(login, home);
        let login_text = machine.login_text.as_deref();
        if mentions(login_text, "bashrc") {
            checks.push((true, format!("{name} loads {rc}")));
        } else {
            checks.push((
                false,
                format!("{name} does not load {rc}, so login shells would miss it (ssh, and every new terminal window on macOS)"),
            ));
            // ~/.profile is also read by shells that are not bash.
            let line = if login.ends_with(".profile") {
                r#"[ -n "$BASH_VERSION" ] && [ -r ~/.bashrc ] && . ~/.bashrc"#
            } else {
                "[ -r ~/.bashrc ] && . ~/.bashrc"
            };
            appends.push(append(&[line.to_string()], login, login_text, false, home));
        }
    }

    let mut steps: Vec<Step> = Vec::new();
    if !appends.is_empty() {
        steps.push(Step {
            about: "This adds the missing startup lines. Run it, then open a new terminal.".to_string(),
            command: appends.join(" && "),
        });
    }

    let config = shell_path(&machine.config_file, home);
    if let Some(variable) = machine.key_in_env {
        checks.push((true, format!("API key found in the environment variable {variable}")));
    } else if machine.key_in_config {
        checks.push((true, format!("API key found in {config}")));
    } else {
        checks.push((false, "no API key is saved".to_string()));
        steps.push(Step {
            about: format!("This asks for your Anthropic API key without showing it, and saves it in {config}."),
            command: key_command(shell, &machine.config_file, home),
        });
    }
    Plan { checks, steps }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine where everything is in place, to take things away from.
    fn machine(shell: Shell) -> Machine {
        let home = PathBuf::from("/home/sam");
        let (rc_file, login_file) = match shell {
            Shell::Bash => (home.join(".bashrc"), Some(home.join(".bash_profile"))),
            Shell::Zsh => (home.join(".zshrc"), None),
            Shell::Fish => (home.join(".config/fish/config.fish"), None),
        };
        Machine {
            shell,
            rc_file,
            rc_text: Some(format!("# mine\n{}\n", shell.init_line())),
            rc_dir_exists: true,
            login_text: login_file.as_ref().map(|_| "[ -r ~/.bashrc ] && . ~/.bashrc\n".to_string()),
            login_file,
            on_path: true,
            bin_dir: Some(home.join(".cargo/bin")),
            key_in_env: None,
            key_in_config: true,
            config_file: home.join(".config/manny/config"),
            home,
        }
    }

    fn commands(machine: &Machine) -> Vec<String> {
        plan(machine).steps.into_iter().map(|step| step.command).collect()
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(quote("/opt/manny-1.0"), "/opt/manny-1.0");
        assert_eq!(quote("my files"), "'my files'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("~/x"), "'~/x'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn writes_paths_under_home_with_a_tilde() {
        let home = Path::new("/home/sam");
        assert_eq!(shell_path(Path::new("/home/sam/src/manny"), home), "~/src/manny");
        assert_eq!(shell_path(Path::new("/home/sam"), home), "~");
        assert_eq!(shell_path(Path::new("/home/sam/my src/manny"), home), "'/home/sam/my src/manny'");
        assert_eq!(shell_path(Path::new("/home/samantha/manny"), home), "/home/samantha/manny");
    }

    #[test]
    fn a_clone_is_updated_by_pulling_and_installing_again() {
        let home = Path::new("/Users/sam");
        assert_eq!(
            update_command_for(Path::new("/Users/sam/claudehome/manny"), true, Some(home)),
            "git -C ~/claudehome/manny pull --ff-only && cargo install --locked --path ~/claudehome/manny"
        );
        assert_eq!(
            update_command_for(Path::new("/srv/my src/manny"), true, None),
            "git -C '/srv/my src/manny' pull --ff-only && cargo install --locked --path '/srv/my src/manny'"
        );
    }

    #[test]
    fn other_copies_are_updated_from_the_repository() {
        // Built by `cargo install --git`, in cargo's own checkout.
        let cargos = Path::new("/home/sam/.cargo/git/checkouts/manny-1a2b3c/4d5e6f7");
        assert_eq!(update_command_for(cargos, true, None), INSTALL);
        // Built from a clone that is no longer there.
        assert_eq!(update_command_for(Path::new("/tmp/manny"), false, None), INSTALL);
        assert_eq!(INSTALL, "cargo install --locked --git https://github.com/sophware/manny");
    }

    #[test]
    fn this_copy_has_an_update_command() {
        let command = update_command();
        assert!(command.starts_with("git -C ") || command == INSTALL, "{command}");
    }

    #[test]
    fn knows_a_shell_by_name_path_or_login_name() {
        assert_eq!(Shell::from_name("bash"), Some(Shell::Bash));
        assert_eq!(Shell::from_name("-bash\n"), Some(Shell::Bash));
        assert_eq!(Shell::from_name("/opt/homebrew/bin/bash"), Some(Shell::Bash));
        assert_eq!(Shell::from_name("/bin/zsh"), Some(Shell::Zsh));
        assert_eq!(Shell::from_name("fish"), Some(Shell::Fish));
        assert_eq!(Shell::from_name("tmux"), None);
        assert_eq!(Shell::from_name(""), None);
    }

    #[test]
    fn nothing_to_do_when_everything_is_in_place() {
        for shell in [Shell::Bash, Shell::Zsh, Shell::Fish] {
            let plan = plan(&machine(shell));
            assert!(plan.steps.is_empty(), "{plan:?}");
            assert!(plan.checks.iter().all(|(done, _)| *done), "{plan:?}");
        }
        let checks = plan(&machine(Shell::Bash)).checks;
        let found: Vec<&str> = checks.iter().map(|(_, what)| what.as_str()).collect();
        assert_eq!(
            found,
            [
                "manny is on your PATH",
                "~/.bashrc loads manny",
                "~/.bash_profile loads ~/.bashrc",
                "API key found in ~/.config/manny/config"
            ]
        );
    }

    #[test]
    fn a_new_machine_gets_the_startup_lines_then_the_key() {
        let mut new = machine(Shell::Bash);
        new.rc_text = None;
        new.login_text = None;
        new.key_in_config = false;
        let plan = plan(&new);
        assert_eq!(plan.checks.iter().filter(|(done, _)| !done).count(), 3);
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            plan.steps[0].command,
            r#"printf '%s\n' 'eval "$(manny --shell-init bash)"' >> ~/.bashrc && printf '%s\n' '[ -r ~/.bashrc ] && . ~/.bashrc' >> ~/.bash_profile"#
        );
        assert_eq!(
            plan.steps[1].command,
            r#"(mkdir -p ~/.config/manny && cd ~/.config/manny && touch config && chmod 600 config && read -rsp 'Anthropic API key: ' key && echo && printf 'api_key = %s\n' "$key" >> config)"#
        );
    }

    #[test]
    fn zsh_and_fish_get_their_own_file_line_and_way_to_read_a_key() {
        let mut zsh = machine(Shell::Zsh);
        zsh.rc_text = Some("# only a comment: eval \"$(manny --shell-init zsh)\"\n".to_string());
        zsh.key_in_config = false;
        let commands_for_zsh = commands(&zsh);
        assert_eq!(commands_for_zsh[0], r#"printf '%s\n' 'eval "$(manny --shell-init zsh)"' >> ~/.zshrc"#);
        assert!(commands_for_zsh[1].contains("read -rs 'key?Anthropic API key: ' && echo"));

        let mut fish = machine(Shell::Fish);
        fish.rc_text = None;
        fish.rc_dir_exists = false;
        fish.key_in_config = false;
        let commands_for_fish = commands(&fish);
        assert_eq!(
            commands_for_fish[0],
            "mkdir -p ~/.config/fish && printf '%s\\n' 'manny --shell-init fish | source' >> ~/.config/fish/config.fish"
        );
        assert_eq!(
            commands_for_fish[1],
            "begin; mkdir -p ~/.config/manny && touch ~/.config/manny/config && chmod 600 ~/.config/manny/config && \
read -s -l -P 'Anthropic API key: ' key && printf 'api_key = %s\\n' $key >> ~/.config/manny/config; end"
        );
    }

    #[test]
    fn a_key_in_the_environment_counts() {
        let mut machine = machine(Shell::Zsh);
        machine.key_in_config = false;
        machine.key_in_env = Some("MANNY_API_KEY");
        let plan = plan(&machine);
        assert!(plan.steps.is_empty());
        assert_eq!(plan.checks.last().unwrap().1, "API key found in the environment variable MANNY_API_KEY");
    }

    #[test]
    fn a_login_file_that_skips_bashrc_gets_the_line() {
        let mut mac = machine(Shell::Bash);
        mac.login_text = Some("export PATH=\"$HOME/.cargo/bin:$PATH\"\n# later: source ~/.bashrc".to_string());
        // The file does not end with a newline, so one goes in first.
        assert_eq!(commands(&mac), [r#"printf '%s\n' '' '[ -r ~/.bashrc ] && . ~/.bashrc' >> ~/.bash_profile"#]);

        // ~/.profile is shared with other shells, which must not read ~/.bashrc.
        mac.login_file = Some(PathBuf::from("/home/sam/.profile"));
        mac.login_text = Some(". \"$HOME/.cargo/env\"\n".to_string());
        assert_eq!(
            commands(&mac),
            [r#"printf '%s\n' '[ -n "$BASH_VERSION" ] && [ -r ~/.bashrc ] && . ~/.bashrc' >> ~/.profile"#]
        );
        mac.login_text = Some("if [ -f \"$HOME/.bashrc\" ]; then . \"$HOME/.bashrc\"; fi\n".to_string());
        assert!(commands(&mac).is_empty());
    }

    #[test]
    fn a_manny_that_is_not_on_path_is_put_there_first() {
        let mut new = machine(Shell::Bash);
        new.on_path = false;
        new.rc_text = Some("alias ll='ls -l'\n".to_string());
        assert_eq!(
            commands(&new),
            [r#"printf '%s\n' 'export PATH="$HOME/.cargo/bin:$PATH"' 'eval "$(manny --shell-init bash)"' >> ~/.bashrc"#]
        );

        // Once the line is in the file, only this terminal is behind.
        new.rc_text = Some("export PATH=\"$HOME/.cargo/bin:$PATH\"\neval \"$(manny --shell-init bash)\"\n".to_string());
        let after = plan(&new);
        assert!(after.steps.is_empty());
        assert_eq!(after.checks[0], (true, "~/.bashrc puts manny on your PATH, from the next terminal you open".to_string()));

        // With manny's line already there, a line added at the end would come too late.
        new.rc_text = Some("eval \"$(manny --shell-init bash)\"\n".to_string());
        let late = plan(&new);
        assert!(late.steps.is_empty());
        assert!(!late.checks[0].0 && late.checks[0].1.ends_with(r#"above the line that loads manny: export PATH="$HOME/.cargo/bin:$PATH""#));
    }

    #[test]
    fn path_lines_suit_the_shell_and_the_folder() {
        let home = Path::new("/home/sam");
        assert_eq!(path_line(Shell::Fish, Path::new("/home/sam/.cargo/bin"), home).unwrap(), "fish_add_path ~/.cargo/bin");
        assert_eq!(path_line(Shell::Zsh, Path::new("/opt/my tools/bin"), home).unwrap(), r#"export PATH="/opt/my tools/bin:$PATH""#);
        assert_eq!(path_line(Shell::Bash, Path::new("/opt/odd\"name"), home), None);
    }
}
