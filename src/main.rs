//! manny: ask in plain words, get the shell command.
//!
//! One request to the Anthropic Messages API per question. The command goes
//! to stdout and everything else to stderr, so `$(manny ...)` is safe to use.

mod pick;
mod setup;
mod windows;

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{json, Value};

const DEFAULT_MODEL: &str = "claude-opus-5-5";
const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_TOKENS: u32 = 4096;
/// The picker takes one keypress per choice, so the list stops at 9.
const MAX_CHOICES: usize = 9;

/// `{STEPS}`, `{INSTALL}` and `{UPDATE}` stand for text that `help` fills in.
const HELP: &str = "\
manny: ask in plain words, get the shell command

USAGE:
    manny [OPTIONS] <what you want to do>
    manny setup     Check this machine and give the command for what is missing
    manny update    Give the command that updates manny

EXAMPLE:
    manny show disk usage of each folder here, biggest first

OPTIONS:
    -m, --model <ID>       Claude model to ask (default: claude-opus-5-5)
    -n, --choices <N>      Ask for up to N different commands, one per line
                           (1 to 9). -3 is short for -n 3
        --pick             Choose between several commands with a keypress and
                           print only that one. The shell setup uses this
        --fill             Like --pick, but type the command onto the prompt
                           instead of printing it. Windows only; the cmd
                           setup uses this
        --shell-init <SH>  Print the setup script for bash, zsh, fish,
                           powershell or cmd
    -h, --help             Show this help
    -V, --version          Show the version

{STEPS}

UPDATE:
    manny update
    It gives you the command for the way this copy was installed:
        {UPDATE}
    Open a new terminal afterwards to load the new shell setup.

SHELL SETUP, one line in your shell's startup file (`manny setup` checks it):
    ~/.bashrc                     eval \"$(manny --shell-init bash)\"
    ~/.zshrc                      eval \"$(manny --shell-init zsh)\"
    ~/.config/fish/config.fish    manny --shell-init fish | source
    PowerShell's $PROFILE         manny --shell-init powershell | Out-String | Invoke-Expression
    cmd                           has no startup file: see `manny --shell-init cmd`
bash also needs its login file (~/.bash_profile) to load ~/.bashrc, because
ssh and every new terminal window on macOS read only that one:
    [ -r ~/.bashrc ] && . ~/.bashrc
After that, `manny <request>` puts the command on your prompt (zsh, fish,
cmd) or in your history, one Up away (bash, PowerShell), and Ctrl+G turns
the words already on your prompt into a command (not in cmd). `manny setup`
and `manny update` hand over their commands the same way.

API KEY (first one found wins):
    MANNY_API_KEY, then ANTHROPIC_API_KEY, then `api_key = ...` in
    ~/.config/manny/config (on Windows, %APPDATA%\\manny\\config)

The config file may also set `model = ...`. MANNY_MODEL overrides it.
MANNY_TIMING=1 also prints how long the answer took and what it used.
To ask about the word `setup` or `update` alone, put -- before it.
manny only prints commands. It never runs them.";

/// The INSTALL section of the help, for the system this copy was built for.
const INSTALL_STEPS: &str = if cfg!(windows) {
    "\
INSTALL on a new machine:
    1. Rust, with rustup-init.exe from https://rustup.rs. It offers to set
       up Microsoft's C++ build tools, which Rust needs. Open a new
       terminal afterwards.
    2. manny:
           {INSTALL}
    3. Your API key, as one line in %APPDATA%\\manny\\config:
           api_key = sk-ant-...
    4. The shell setup below, for PowerShell or cmd."
} else {
    "\
INSTALL on a new machine:
    1. A C compiler:
           sudo apt install build-essential     (Debian, Ubuntu)
           xcode-select --install               (macOS)
    2. Rust, then open a new terminal:
           curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
    3. manny:
           {INSTALL}
    4. Your startup files and API key:
           manny setup
       It checks them and gives you the command for what is missing. Run
       that, and repeat until it says everything is set up. If `manny` is
       not found yet, start it as ~/.cargo/bin/manny setup"
};

fn help() -> String {
    HELP.replace("{STEPS}", INSTALL_STEPS)
        .replace("{INSTALL}", setup::INSTALL)
        .replace("{UPDATE}", &update_command())
}

/// The command that updates this copy of manny, written for the shell it
/// will be run in.
fn update_command() -> String {
    if cfg!(windows) {
        if let Some(command) = windows::update_command(windows::shell_name()) {
            return command;
        }
    }
    setup::update_command()
}

/// What went wrong, with the exit code that tells scripts which kind it was.
#[derive(Debug)]
struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn usage(message: impl Into<String>) -> Self {
        Failure { code: 2, message: message.into() }
    }
    fn config(message: impl Into<String>) -> Self {
        Failure { code: 3, message: message.into() }
    }
    fn network(message: impl Into<String>) -> Self {
        Failure { code: 4, message: message.into() }
    }
    fn api(message: impl Into<String>) -> Self {
        Failure { code: 5, message: message.into() }
    }
    /// Leaving the picker without choosing. 130 is what shells report for
    /// Ctrl+C, and there is nothing to say about it.
    fn cancelled() -> Self {
        Failure { code: 130, message: String::new() }
    }
}

#[derive(Debug, Default, PartialEq)]
struct Config {
    api_key: Option<String>,
    model: Option<String>,
}

/// Parses `key = value` lines. Blank lines and `#` comments are skipped, and
/// values may be wrapped in single or double quotes.
fn parse_config(text: &str) -> Config {
    let mut config = Config::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "api_key" => config.api_key = Some(value.to_string()),
            "model" => config.model = Some(value.to_string()),
            _ => {}
        }
    }
    config
}

/// The config file as messages name it.
const CONFIG_FILE: &str = if cfg!(windows) { r"%APPDATA%\manny\config" } else { "~/.config/manny/config" };

/// Where the config file may be, the preferred place first.
fn config_paths() -> Vec<PathBuf> {
    let folder = |name: &str| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(base) = folder("XDG_CONFIG_HOME") {
        return vec![base.join("manny").join("config")];
    }
    let mut paths = Vec::new();
    if cfg!(windows) {
        paths.extend(folder("APPDATA").map(|base| base.join("manny").join("config")));
    }
    // On Windows this is also where `~/.config` is for Git Bash, so a file
    // made by following the Linux steps there is found.
    let home = folder("HOME").or_else(|| if cfg!(windows) { folder("USERPROFILE") } else { None });
    paths.extend(home.map(|home| home.join(".config").join("manny").join("config")));
    paths
}

/// Windows PowerShell's `>` and older versions of Notepad save text as
/// UTF-16, or as UTF-8 behind a byte-order mark. Both are read as text.
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let units: Vec<u16> = rest.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).into_owned()
}

fn load_config() -> Config {
    config_paths()
        .iter()
        .find_map(|path| fs::read(path).ok())
        .map(|bytes| parse_config(&decode_text(&bytes)))
        .unwrap_or_default()
}

fn env_nonempty(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[derive(Debug, PartialEq)]
enum Invocation {
    Help,
    Version,
    /// Print the setup script for the named shell.
    ShellInit(String),
    /// Print the command that updates this copy of manny.
    Update,
    /// Check the startup files and API key, for the named shell or the one
    /// manny was started from.
    Setup(Option<setup::Shell>),
    Ask { question: String, model: Option<String>, choices: usize },
}

#[derive(Debug, PartialEq)]
struct Cli {
    invocation: Invocation,
    /// The shell integration is reading stdout and will put what it finds on
    /// the prompt, so only a command may go there.
    pick: bool,
    /// As `pick`, and the command is to be typed onto the prompt from here
    /// instead of printed.
    fill: bool,
}

fn parse_choices(value: &str) -> Result<usize, Failure> {
    match value.parse::<usize>() {
        Ok(count) if (1..=MAX_CHOICES).contains(&count) => Ok(count),
        _ => Err(Failure::usage(format!("the number of choices must be 1 to {MAX_CHOICES}, not {value}"))),
    }
}

fn parse_args(args: &[String]) -> Result<Cli, Failure> {
    let mut model = None;
    let mut choices = 1;
    let mut pick = false;
    let mut fill = false;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    let mut options_done = false;
    while i < args.len() {
        let arg = args[i].as_str();
        if options_done || !arg.starts_with('-') || arg == "-" {
            words.push(arg);
        } else if arg == "--" {
            options_done = true;
        } else if arg == "-h" || arg == "--help" {
            return Ok(Cli { invocation: Invocation::Help, pick, fill });
        } else if arg == "-V" || arg == "--version" {
            return Ok(Cli { invocation: Invocation::Version, pick, fill });
        } else if arg == "--pick" {
            pick = true;
        } else if arg == "--fill" {
            pick = true;
            fill = true;
        } else if arg == "--shell-init" {
            i += 1;
            let shell = args.get(i).ok_or_else(|| Failure::usage(format!("--shell-init needs {SHELL_INIT_NAMES}")))?;
            return Ok(Cli { invocation: Invocation::ShellInit(shell.clone()), pick, fill });
        } else if let Some(shell) = arg.strip_prefix("--shell-init=") {
            return Ok(Cli { invocation: Invocation::ShellInit(shell.to_string()), pick, fill });
        } else if arg == "-n" || arg == "--choices" {
            i += 1;
            let value = args.get(i).ok_or_else(|| Failure::usage(format!("{arg} needs a number")))?;
            choices = parse_choices(value)?;
        } else if let Some(value) = arg.strip_prefix("--choices=") {
            choices = parse_choices(value)?;
        } else if arg.len() == 2 && matches!(arg.as_bytes()[1], b'1'..=b'9') {
            choices = parse_choices(&arg[1..])?;
        } else if arg == "-m" || arg == "--model" {
            i += 1;
            let value = args.get(i).ok_or_else(|| Failure::usage(format!("{arg} needs a model id")))?;
            model = Some(value.clone());
        } else if let Some(value) = arg.strip_prefix("--model=") {
            model = Some(value.to_string());
        } else {
            return Err(Failure::usage(format!(
                "unknown option {arg} (put -- before a question that starts with a dash)"
            )));
        }
        i += 1;
    }
    // A word that is the whole request is a subcommand. After `--` it is a
    // question like any other.
    if !options_done {
        let invocation = match words.as_slice() {
            ["update"] => Some(Invocation::Update),
            ["setup"] => Some(Invocation::Setup(None)),
            ["setup", shell] => setup::Shell::from_name(shell).map(|shell| Invocation::Setup(Some(shell))),
            _ => None,
        };
        if let Some(invocation) = invocation {
            return Ok(Cli { invocation, pick, fill });
        }
    }
    let question = words.join(" ").trim().to_string();
    if question.is_empty() {
        return Err(Failure::usage("nothing to ask. Try: manny find files bigger than 1GB in my home folder"));
    }
    Ok(Cli { invocation: Invocation::Ask { question, model, choices }, pick, fill })
}

/// The shells `--shell-init` has a script for, as messages list them.
const SHELL_INIT_NAMES: &str = "bash, zsh, fish, powershell or cmd";

fn shell_init(shell: &str) -> Result<&'static str, Failure> {
    match shell {
        "bash" => Ok(include_str!("../shell/manny.bash")),
        "zsh" => Ok(include_str!("../shell/manny.zsh")),
        "fish" => Ok(include_str!("../shell/manny.fish")),
        // One script serves Windows PowerShell 5.1 and PowerShell 7.
        "powershell" | "pwsh" => Ok(include_str!("../shell/manny.ps1")),
        "cmd" => Ok(include_str!("../shell/manny.cmd")),
        other => Err(Failure::usage(format!("no setup script for {other}. Choose {SHELL_INIT_NAMES}"))),
    }
}

/// The system's name, so answers use the right package manager, paths and
/// flags: the distribution from /etc/os-release on Linux, or macOS or
/// Windows and its version.
fn distro() -> String {
    if cfg!(windows) {
        return windows::system_name();
    }
    if cfg!(target_os = "macos") {
        return match macos_version() {
            Some(version) => format!("macOS {version}"),
            None => "macOS".to_string(),
        };
    }
    let text = fs::read_to_string("/etc/os-release").unwrap_or_default();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            return value.trim_matches('"').to_string();
        }
    }
    "Linux".to_string()
}

/// The macOS version as `sw_vers` reports it, such as `15.1`.
fn macos_version() -> Option<String> {
    let output = Command::new("/usr/bin/sw_vers").arg("-productVersion").output().ok()?;
    let version = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (output.status.success() && !version.is_empty()).then_some(version)
}

fn shell() -> String {
    // Windows has no SHELL, and its shells differ too much to assume one.
    if cfg!(windows) {
        return windows::shell_label(windows::shell_name());
    }
    env::var("SHELL")
        .ok()
        .and_then(|path| path.rsplit('/').next().map(str::to_string))
        .filter(|name| !name.is_empty())
        // With SHELL unset, assume the system's default shell.
        .unwrap_or_else(|| if cfg!(target_os = "macos") { "zsh" } else { "bash" }.to_string())
}

/// One marker per GNU package that Homebrew and MacPorts install under a
/// `g` name: coreutils, sed, findutils, grep, awk and tar.
const GNU_MARKERS: [&str; 6] = ["gls", "gsed", "gfind", "ggrep", "gawk", "gtar"];

/// GNU tools installed beside the BSD ones that macOS ships.
#[derive(Debug, Default, PartialEq)]
struct GnuTools {
    /// `gnubin` directories ahead of /usr/bin on PATH. The tools in them are
    /// GNU versions under the usual names, so `sed` there is GNU sed.
    unprefixed_dirs: Vec<String>,
    /// Markers found on PATH, in the order of `GNU_MARKERS`.
    prefixed: Vec<&'static str>,
}

fn find_gnu_tools(path: &OsStr, exists: impl Fn(&Path) -> bool) -> GnuTools {
    let dirs: Vec<PathBuf> = env::split_paths(path).filter(|dir| dir.is_absolute()).collect();
    let system = dirs
        .iter()
        .position(|dir| dir == Path::new("/usr/bin") || dir == Path::new("/bin"))
        .unwrap_or(dirs.len());
    GnuTools {
        unprefixed_dirs: dirs[..system]
            .iter()
            .filter(|dir| dir.ends_with("libexec/gnubin") && exists(dir))
            .map(|dir| dir.display().to_string())
            .collect(),
        prefixed: GNU_MARKERS
            .into_iter()
            .filter(|name| dirs.iter().any(|dir| exists(&dir.join(name))))
            .collect(),
    }
}

/// What Claude needs to know to write commands that work on macOS, where
/// the standard tools are BSD ones and many GNU options do not exist.
fn macos_notes(shell_path: &str, gnu: &GnuTools) -> String {
    let mut notes = String::from(
        "macOS ships the BSD versions of the standard tools, not the GNU ones, so write only \
options that the macOS man pages document: for example `sed -i ''` rather than `sed -i`, \
`stat -f` rather than `stat -c`, `date -v` rather than `date -d`, and `du -d 1` rather than \
`du --max-depth=1`. Where Linux and macOS use different tools for a job, use the macOS one.",
    );
    if !gnu.unprefixed_dirs.is_empty() {
        notes.push_str(&format!(
            " The exception is whatever is in {}, ahead of /usr/bin on their PATH: those \
tools are the GNU versions under their usual names and take GNU options.",
            gnu.unprefixed_dirs.join(" and ")
        ));
    }
    if !gnu.prefixed.is_empty() {
        let names: Vec<String> = gnu
            .prefixed
            .iter()
            .map(|name| match *name {
                "gls" => "the GNU coreutils with a `g` prefix (`gls`, `gdate`, `gstat` and the rest)".to_string(),
                "gfind" => "`gfind` and `gxargs`".to_string(),
                name => format!("`{name}`"),
            })
            .collect();
        notes.push_str(&format!(
            " GNU versions are also installed under their own names: {}. Use one of them only \
when the BSD tool cannot do the job.",
            names.join(", ")
        ));
    }
    if shell_path == "/bin/bash" {
        notes.push_str(
            " Their bash is the 3.2 that comes with macOS, so avoid what bash 4 added, such as \
associative arrays, `mapfile`, `${var,,}`, `**` globbing, `|&` and `&>>`.",
        );
    }
    // Without this, "how much memory is free" reports the "Pages free" count,
    // which was 127 MB on a 32 GB Mac that memory_pressure called 45% free.
    notes.push_str(
        " Free or available memory is not `vm_stat`'s \"Pages free\" alone, which macOS keeps near \
zero on purpose: for a figure in bytes add the free, inactive, speculative and purgeable \
pages, with the total from `sysctl -n hw.memsize`; to judge whether memory is short, use the \
free percentage that `memory_pressure` prints.",
    );
    notes
}

/// Notes for the system prompt that only apply on some systems.
fn platform_notes() -> Option<String> {
    if cfg!(windows) {
        return Some(windows::notes(windows::shell_name()));
    }
    if !cfg!(target_os = "macos") {
        return None;
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let shell_path = env::var("SHELL").unwrap_or_default();
    Some(macos_notes(&shell_path, &find_gnu_tools(&path, |file| file.exists())))
}

fn system_prompt(distro: &str, shell: &str) -> String {
    format!(
        "You turn a plain-language request into one shell command for someone working in a \
terminal. Their system is {distro} and their shell is {shell}.\n\n\
Your reply is pasted straight onto their command line, so reply with the command alone: no \
explanation, no Markdown, no code fences, no leading `$`. Keep it to a single line, joining \
steps with pipes, `&&` or `;` when the task needs more than one.\n\n\
Prefer tools that ship with their system, and the flags those tools actually document. Honour \
every restriction they state, such as \"without sudo\" or \"don't use find\". Where the command \
needs a value they did not give, use an obvious placeholder in capitals, such as FILE or HOST.\n\n\
If the request is too vague to answer with a command, or no command can do it, reply with a \
single line that starts with `# ` and says what you need to know."
    )
}

/// Added to the system prompt when more than one command was asked for.
fn choices_prompt(choices: usize) -> String {
    format!(
        "\n\nThis time they want a choice, so reply with up to {choices} commands, one per line, best \
first. Each line is a complete command that does the whole job by itself. Make the lines \
different approaches, such as another tool or another trade-off between speed and detail, not \
one command with small changes, and give fewer lines when there are fewer good ways to do it. \
No numbering, and nothing but the commands."
    )
}

/// The fallback parameter is only sent to the models that accept it.
fn accepts_fallbacks(model: &str) -> bool {
    ["claude-opus-5", "claude-sonnet-5-5", "claude-fable-5", "claude-mythos-5"]
        .iter()
        .any(|prefix| model.starts_with(prefix))
}

fn request_body(model: &str, system: &str, question: &str) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "system": system,
        "output_config": {"effort": "low"},
        "messages": [{"role": "user", "content": question}],
    });
    if accepts_fallbacks(model) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Removes the wrapping a model sometimes adds despite being asked not to:
/// a code fence, backticks around the whole answer, or a leading `$ `.
fn clean_output(text: &str) -> String {
    let mut text = text.trim();
    if text.starts_with("```") {
        let inner = text.trim_start_matches('`');
        // Drop a language tag such as `bash` on the opening fence line.
        let inner = match inner.split_once('\n') {
            Some((first, rest)) if !first.contains(' ') => rest,
            _ => inner,
        };
        text = inner.trim().trim_end_matches('`').trim();
    } else if text.len() > 1 && text.starts_with('`') && text.ends_with('`') && !text[1..text.len() - 1].contains('`') {
        text = text[1..text.len() - 1].trim();
    }
    text.strip_prefix("$ ").unwrap_or(text).trim().to_string()
}

/// Drops the `1. ` or `- ` a model may put in front of each line of a list.
fn strip_list_marker(line: &str) -> &str {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    if digits > 0 && digits <= 2 {
        if let Some(command) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return command.trim_start();
        }
    }
    line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).map_or(line, str::trim_start)
}

/// Splits a reply into the commands on offer, best first. When one command
/// was asked for the whole reply is that command, as it always was.
fn split_choices(reply: &str, choices: usize) -> Vec<String> {
    if choices <= 1 {
        return vec![reply.to_string()];
    }
    let mut commands: Vec<String> = Vec::new();
    for line in reply.lines() {
        let command = clean_output(strip_list_marker(line.trim()));
        if !command.is_empty() && !commands.contains(&command) {
            commands.push(command);
        }
    }
    // A `# ` line is a note, not something to run. Keep it only when it is
    // all there is, which is how manny says it needs to know more.
    if commands.iter().any(|command| !command.starts_with('#')) {
        commands.retain(|command| !command.starts_with('#'));
    }
    commands.truncate(choices);
    commands
}

/// Pulls the command out of a Messages API response.
fn extract_command(response: &Value) -> Result<String, Failure> {
    let stop_reason = response["stop_reason"].as_str().unwrap_or("");
    if stop_reason == "refusal" {
        return Err(Failure::api("Claude declined to answer this request."));
    }
    let text: String = response["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect()
        })
        .unwrap_or_default();
    let command = clean_output(&text);
    if command.is_empty() {
        return Err(Failure::api(if stop_reason == "max_tokens" {
            "the answer was cut off before a command was written. Try a simpler request.".to_string()
        } else {
            "Claude returned no command. Try rephrasing the request.".to_string()
        }));
    }
    Ok(command)
}

fn api_error_message(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.trim().chars().take(200).collect());
    let key_rejected = format!("the API key was rejected. Check MANNY_API_KEY or {CONFIG_FILE}");
    let summary = match status {
        401 => key_rejected.as_str(),
        403 => "this API key is not allowed to do that",
        404 => "the model was not found. Check --model or MANNY_MODEL",
        413 => "the request was too large",
        429 => "rate limited or out of credits",
        529 => "the API is overloaded right now",
        500..=599 => "the API had a server error",
        _ => "the API rejected the request",
    };
    if detail.is_empty() {
        format!("{summary} (HTTP {status})")
    } else {
        format!("{summary} (HTTP {status}): {detail}")
    }
}

fn is_retryable(status: u16) -> bool {
    matches!(status, 408 | 409 | 429) || status >= 500
}

/// Why a request produced no usable reply.
enum SendError {
    /// The API answered with an error status.
    Api { status: u16, body: String },
    /// Nothing usable came back at all.
    Network(String),
}

impl SendError {
    fn is_retryable(&self) -> bool {
        match self {
            SendError::Api { status, .. } => is_retryable(*status),
            SendError::Network(_) => true,
        }
    }

    fn into_failure(self) -> Failure {
        match self {
            SendError::Api { status, body } => Failure::api(api_error_message(status, &body)),
            SendError::Network(message) => Failure::network(message),
        }
    }
}

fn send(agent: &ureq::Agent, url: &str, api_key: &str, body: &Value) -> Result<Value, SendError> {
    let mut request = agent
        .post(url)
        .set("x-api-key", api_key)
        .set("anthropic-version", API_VERSION)
        .set("content-type", "application/json");
    if body.get("fallbacks").is_some() {
        request = request.set("anthropic-beta", FALLBACK_BETA);
    }
    match request.send_json(body) {
        Ok(response) => response
            .into_json::<Value>()
            .map_err(|e| SendError::Network(format!("could not read the API's reply: {e}"))),
        Err(ureq::Error::Status(status, response)) => {
            Err(SendError::Api { status, body: response.into_string().unwrap_or_default() })
        }
        Err(ureq::Error::Transport(transport)) => {
            Err(SendError::Network(format!("could not reach the API. Are you online? ({transport})")))
        }
    }
}

/// The request without an optional setting the API just rejected, if that is
/// what the error says. Older models refuse `effort`, and a model outside the
/// list in `accepts_fallbacks` may refuse `fallbacks`; neither is needed to
/// get a command, so the request is worth sending again without it.
fn without_rejected_setting(body: &Value, status: u16, error_body: &str) -> Option<Value> {
    if status != 400 {
        return None;
    }
    let message = error_body.to_lowercase();
    for (word, field) in [("effort", "output_config"), ("fallback", "fallbacks")] {
        if message.contains(word) && body.get(field).is_some() {
            let mut trimmed = body.clone();
            trimmed.as_object_mut()?.remove(field);
            return Some(trimmed);
        }
    }
    None
}

/// One line for MANNY_TIMING: how long the API took and what the answer used.
fn timing_line(response: &Value, api: Duration, total: Duration) -> String {
    let usage = &response["usage"];
    format!(
        "timing api_ms={} total_ms={} model={} input_tokens={} output_tokens={} thinking_tokens={}",
        api.as_millis(),
        total.as_millis(),
        response["model"].as_str().unwrap_or("unknown"),
        usage["input_tokens"].as_u64().unwrap_or(0),
        usage["output_tokens"].as_u64().unwrap_or(0),
        usage["output_tokens_details"]["thinking_tokens"].as_u64().unwrap_or(0),
    )
}

/// HTTPS settings that have the operating system check the server's
/// certificate, so an authority the machine trusts (a company proxy's, say)
/// is trusted here too. Loading the system's root certificates up front gives
/// the same trust, but on macOS that costs about 180 ms on every run.
fn tls_config() -> Result<rustls::ClientConfig, rustls::Error> {
    Ok(rustls::ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth())
}

fn ask(
    question: &str,
    model: &str,
    api_key: &str,
    base_url: &str,
    choices: usize,
    started: Instant,
) -> Result<String, Failure> {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(60))
        .user_agent(concat!("manny/", env!("CARGO_PKG_VERSION")));
    // If the system verifier cannot be set up, ureq's own default still checks
    // certificates, against the Mozilla roots built into the binary.
    if let Ok(config) = tls_config() {
        builder = builder.tls_config(Arc::new(config));
    }
    let agent = builder.build();
    let url = format!("{}/v1/messages", base_url.trim_end_matches('/'));
    let mut system = system_prompt(&distro(), &shell());
    if let Some(notes) = platform_notes() {
        system.push_str("\n\n");
        system.push_str(&notes);
    }
    if choices > 1 {
        system.push_str(&choices_prompt(choices));
    }
    let mut body = request_body(model, &system, question);

    // One retry covers a dropped connection or a brief overload without
    // making a real outage feel like a hang.
    let mut retried = false;
    let sent = Instant::now();
    let response = loop {
        let error = match send(&agent, &url, api_key, &body) {
            Ok(response) => break response,
            Err(error) => error,
        };
        if let SendError::Api { status, body: error_body } = &error {
            if let Some(trimmed) = without_rejected_setting(&body, *status, error_body) {
                body = trimmed;
                continue;
            }
        }
        if retried || !error.is_retryable() {
            return Err(error.into_failure());
        }
        retried = true;
        std::thread::sleep(Duration::from_millis(400));
    };
    if env_nonempty("MANNY_TIMING").is_some_and(|value| value != "0") {
        eprintln!("manny: {}", timing_line(&response, sent.elapsed(), started.elapsed()));
    }
    extract_command(&response)
}

/// The shell `manny setup` is for when none was named. On Windows that is
/// the one manny was started from, which may be the bash of Git Bash.
fn setup_shell() -> Option<setup::Shell> {
    if cfg!(windows) {
        return setup::Shell::from_name(windows::shell_name());
    }
    setup::detect_shell()
}

/// Gives a command to whoever asked for it: typed onto the prompt where
/// --fill asked for that and the console lets a program do it, printed
/// otherwise.
fn hand_over(command: &str, fill: bool) {
    if !(fill && pick::type_onto_prompt(command)) {
        println!("{command}");
    }
}

/// `manny setup`: says what is in place on stderr, and prints the command
/// for the first thing that is missing on stdout, where the shell setup
/// picks it up like any suggested command.
fn run_setup(named: Option<setup::Shell>, from_shell_setup: bool, fill: bool) -> Result<(), Failure> {
    let shell = named.or_else(setup_shell).ok_or_else(|| {
        // cmd and PowerShell are set up in ways `manny setup` does not check yet.
        Failure::usage(if cfg!(windows) {
            "manny setup does not cover PowerShell and cmd yet. The line to add is at the top of \
`manny --shell-init powershell` and of `manny --shell-init cmd`"
        } else {
            "could not tell which shell you use. Say which: manny setup bash (or zsh, or fish)"
        })
    })?;
    let key_in_env = ["MANNY_API_KEY", "ANTHROPIC_API_KEY"].into_iter().find(|name| env_nonempty(name).is_some());
    let config_file = config_paths().into_iter().next();
    let machine = setup::look(shell, config_file, key_in_env, load_config().api_key.is_some())
        .ok_or_else(|| Failure::config("HOME is not set, so there are no startup files to check"))?;
    let plan = setup::plan(&machine);

    eprintln!("manny setup, for {}:", shell.name());
    for (mark, what) in &plan.checks {
        let mark = match mark {
            setup::Mark::Ok => "ok   ",
            setup::Mark::ToDo => "to do",
            setup::Mark::Note => "note ",
        };
        eprintln!("  {mark}  {what}");
    }
    // Run straight from a terminal, not through the shell setup, which has
    // its own way of handing the command over.
    let bare = !from_shell_setup && io::stdout().is_terminal();
    let Some(step) = plan.steps.first() else {
        if plan.checks.iter().all(|(mark, _)| *mark == setup::Mark::Ok) {
            eprintln!("Everything is set up.");
        } else if plan.checks.iter().all(|(mark, _)| *mark != setup::Mark::ToDo) {
            eprintln!("Everything manny needs is set up. The note above may still matter to you.");
        } else {
            // A line that has to go above another cannot be added by a command.
            eprintln!("What is left is for you to do by hand.");
        }
        if bare {
            eprintln!("This terminal has not loaded the shell setup. Open a new one to use it.");
        }
        return Ok(());
    };
    if plan.steps.len() > 1 {
        eprintln!("Step 1 of {}. {} Then run `manny setup` again.", plan.steps.len(), step.about);
    } else {
        eprintln!("{}", step.about);
    }
    hand_over(&step.command, fill);
    if bare {
        eprintln!("Copy that line and run it. Nothing has changed yet.");
    }
    Ok(())
}

fn run() -> Result<(), Failure> {
    let started = Instant::now();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut cli = parse_args(&args)?;
    // --fill is for a prompt to type onto. With a pipe or a file on either
    // side there is none, and the plain command is what is wanted.
    if cli.fill && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        cli.fill = false;
        cli.pick = false;
    }
    // With --pick, stdout is what lands on the prompt, so text that is not a
    // command to run goes to the terminal through stderr instead.
    let inform = |text: &str| if cli.pick { eprintln!("{text}") } else { println!("{text}") };
    let (question, model_flag, choices) = match cli.invocation {
        Invocation::Help => {
            inform(&help());
            return Ok(());
        }
        Invocation::Version => {
            inform(concat!("manny ", env!("CARGO_PKG_VERSION")));
            return Ok(());
        }
        Invocation::ShellInit(shell) => {
            inform(shell_init(&shell)?.trim_end());
            return Ok(());
        }
        Invocation::Update => {
            hand_over(&update_command(), cli.fill);
            return Ok(());
        }
        Invocation::Setup(shell) => return run_setup(shell, cli.pick, cli.fill),
        Invocation::Ask { question, model, choices } => (question, model, choices),
    };

    let config = load_config();
    let api_key = env_nonempty("MANNY_API_KEY")
        .or_else(|| env_nonempty("ANTHROPIC_API_KEY"))
        .or(config.api_key)
        .ok_or_else(|| {
            Failure::config(format!(
                "no API key found. Set MANNY_API_KEY, or put `api_key = ...` in {CONFIG_FILE}"
            ))
        })?;
    let model = model_flag
        .or_else(|| env_nonempty("MANNY_MODEL"))
        .or(config.model)
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());
    let base_url = env_nonempty("MANNY_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_string());

    let reply = ask(&question, &model, &api_key, &base_url, choices, started)?;
    let commands = split_choices(&reply, choices);
    if !cli.pick {
        for command in &commands {
            println!("{command}");
        }
        return Ok(());
    }

    // One line starting with `#` is manny saying what it needs to know. It
    // is for reading, so it stays off the prompt.
    if let [note] = commands.as_slice() {
        if let Some(note) = note.strip_prefix('#').filter(|note| !note.contains('\n')) {
            eprintln!("manny: {}", note.trim());
            return Ok(());
        }
    }
    let chosen = if commands.len() > 1 {
        match pick::choose(&commands) {
            pick::Choice::Picked(index) => index,
            pick::Choice::Cancelled => return Err(Failure::cancelled()),
            pick::Choice::NoTerminal => 0,
        }
    } else {
        pick::discard_typeahead();
        0
    };
    hand_over(&commands[chosen], cli.fill);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            if !failure.message.is_empty() {
                eprintln!("manny: {}", failure.message);
            }
            ExitCode::from(failure.code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn asking(question: &str, model: Option<&str>, choices: usize, pick: bool) -> Cli {
        let invocation =
            Invocation::Ask { question: question.into(), model: model.map(str::to_string), choices };
        Cli { invocation, pick, fill: false }
    }

    #[test]
    fn joins_words_into_one_question() {
        let parsed = parse_args(&args(&["list", "open", "ports"])).unwrap();
        assert_eq!(parsed, asking("list open ports", None, 1, false));
    }

    #[test]
    fn reads_model_flag_in_both_forms() {
        for form in [&["-m", "claude-haiku-5-5", "hi"][..], &["--model=claude-haiku-5-5", "hi"][..]] {
            let parsed = parse_args(&args(form)).unwrap();
            assert_eq!(parsed, asking("hi", Some("claude-haiku-5-5"), 1, false));
        }
    }

    #[test]
    fn double_dash_allows_a_question_starting_with_a_dash() {
        let parsed = parse_args(&args(&["--", "-rf", "what does it mean"])).unwrap();
        assert_eq!(parsed, asking("-rf what does it mean", None, 1, false));
    }

    #[test]
    fn rejects_empty_question_and_unknown_options() {
        assert_eq!(parse_args(&args(&[])).unwrap_err().code, 2);
        assert_eq!(parse_args(&args(&["--nope", "x"])).unwrap_err().code, 2);
        assert_eq!(parse_args(&args(&["hi", "--model"])).unwrap_err().code, 2);
    }

    #[test]
    fn reads_the_number_of_choices_in_every_form() {
        for form in [&["-n", "3", "hi"][..], &["--choices", "3", "hi"][..], &["--choices=3", "hi"][..], &["-3", "hi"][..]] {
            assert_eq!(parse_args(&args(form)).unwrap(), asking("hi", None, 3, false));
        }
        for bad in [&["-n", "0", "hi"][..], &["-n", "10", "hi"][..], &["-n", "many", "hi"][..], &["hi", "-n"][..]] {
            assert_eq!(parse_args(&args(bad)).unwrap_err().code, 2);
        }
        // After `--` a dash and a digit are part of the question again.
        assert_eq!(parse_args(&args(&["--", "-3", "hi"])).unwrap(), asking("-3 hi", None, 1, false));
    }

    #[test]
    fn pick_is_remembered_for_help_and_version_too() {
        assert_eq!(parse_args(&args(&["--pick", "-3", "hi"])).unwrap(), asking("hi", None, 3, true));
        assert_eq!(parse_args(&args(&["--pick", "--help"])).unwrap(), Cli { invocation: Invocation::Help, pick: true, fill: false });
        assert_eq!(
            parse_args(&args(&["-V"])).unwrap(),
            Cli { invocation: Invocation::Version, pick: false, fill: false }
        );
    }

    #[test]
    fn fill_also_picks() {
        let parsed = parse_args(&args(&["--fill", "-3", "hi"])).unwrap();
        assert!(parsed.pick && parsed.fill);
        assert_eq!(parsed.invocation, asking("hi", None, 3, false).invocation);
    }

    #[test]
    fn shell_init_names_a_shell_and_knows_five() {
        for form in [&["--shell-init", "zsh"][..], &["--shell-init=zsh"][..]] {
            assert_eq!(parse_args(&args(form)).unwrap().invocation, Invocation::ShellInit("zsh".into()));
        }
        assert_eq!(parse_args(&args(&["--shell-init"])).unwrap_err().code, 2);
        for shell in ["bash", "zsh", "fish"] {
            assert!(shell_init(shell).unwrap().contains("command manny --pick"));
        }
        assert!(shell_init("powershell").unwrap().contains("AddToHistory"));
        assert_eq!(shell_init("pwsh").unwrap(), shell_init("powershell").unwrap());
        assert!(shell_init("cmd").unwrap().contains("doskey manny=manny.exe --fill $*"));
        // PowerShell and cmd read these in the console's code page, which
        // only agrees with UTF-8 on ASCII.
        assert!(shell_init("powershell").unwrap().is_ascii() && shell_init("cmd").unwrap().is_ascii());
        assert!(shell_init("tcsh").unwrap_err().message.contains("powershell or cmd"));
    }

    #[test]
    fn update_and_setup_are_subcommands_only_as_the_whole_request() {
        let invocation = |words: &[&str]| parse_args(&args(words)).unwrap().invocation;
        assert_eq!(invocation(&["update"]), Invocation::Update);
        assert_eq!(invocation(&["setup"]), Invocation::Setup(None));
        assert_eq!(invocation(&["setup", "zsh"]), Invocation::Setup(Some(setup::Shell::Zsh)));
        // The shell setup passes --pick along.
        assert_eq!(parse_args(&args(&["--pick", "update"])).unwrap(), Cli { invocation: Invocation::Update, pick: true, fill: false });
        // Anything longer, or anything after `--`, is a question.
        assert_eq!(parse_args(&args(&["update", "all", "packages"])).unwrap(), asking("update all packages", None, 1, false));
        assert_eq!(parse_args(&args(&["setup", "nginx"])).unwrap(), asking("setup nginx", None, 1, false));
        assert_eq!(parse_args(&args(&["--", "update"])).unwrap(), asking("update", None, 1, false));
    }

    #[test]
    fn help_covers_installing_and_updating() {
        let help = help();
        assert!(help.contains("INSTALL on a new machine:") && help.contains(setup::INSTALL));
        assert!(help.contains("UPDATE:") && help.contains(&update_command()));
        assert!(!help.contains('{'), "a placeholder was left in:\n{help}");
    }

    #[test]
    fn one_choice_keeps_the_whole_reply() {
        assert_eq!(split_choices("ls -la\nsecond line", 1), vec!["ls -la\nsecond line"]);
    }

    #[test]
    fn several_choices_are_split_cleaned_and_capped() {
        let reply = "1. du -sh * | sort -hr\n\n2) `ncdu .`\n- du -sh * | sort -hr\n$ ls -lS\n* tree -h";
        assert_eq!(split_choices(reply, 3), vec!["du -sh * | sort -hr", "ncdu .", "ls -lS"]);
        // A command may start with digits; only a list marker is removed.
        assert_eq!(split_choices("7z l FILE\n2to3 -w FILE", 3), vec!["7z l FILE", "2to3 -w FILE"]);
    }

    #[test]
    fn a_note_survives_only_when_it_is_the_whole_reply() {
        assert_eq!(split_choices("# which folder?", 3), vec!["# which folder?"]);
        assert_eq!(split_choices("# two ways\nls\ntree", 3), vec!["ls", "tree"]);
    }

    #[test]
    fn several_choices_are_asked_for_in_the_prompt() {
        assert!(choices_prompt(3).contains("up to 3 commands, one per line"));
    }

    #[test]
    fn parses_config_lines() {
        let config = parse_config("# comment\napi_key = \"sk-test\"\n\nmodel=claude-sonnet-5-5\nother = 1\nbroken\n");
        assert_eq!(
            config,
            Config { api_key: Some("sk-test".into()), model: Some("claude-sonnet-5-5".into()) }
        );
    }

    // The paths are Unix ones, which Windows splits and judges differently.
    #[cfg(unix)]
    #[test]
    fn finds_gnu_tools_on_path() {
        let path = OsStr::new(
            "/opt/homebrew/opt/gnu-sed/libexec/gnubin:/opt/homebrew/bin:bin:/usr/bin:/bin:\
/opt/homebrew/opt/coreutils/libexec/gnubin",
        );
        let installed = [
            "/opt/homebrew/opt/gnu-sed/libexec/gnubin",
            "/opt/homebrew/opt/coreutils/libexec/gnubin",
            "/opt/homebrew/bin/gsed",
            "/opt/homebrew/bin/gls",
            "bin/gawk",
        ];
        let tools = find_gnu_tools(path, |file| installed.iter().any(|known| file == Path::new(known)));
        // The coreutils directory comes after /usr/bin, so `ls` is still the BSD one.
        assert_eq!(
            tools,
            GnuTools {
                unprefixed_dirs: vec!["/opt/homebrew/opt/gnu-sed/libexec/gnubin".into()],
                prefixed: vec!["gls", "gsed"],
            }
        );
        assert_eq!(find_gnu_tools(path, |_| false), GnuTools::default());
        assert_eq!(find_gnu_tools(OsStr::new(""), |_| true), GnuTools::default());
    }

    #[test]
    fn macos_notes_cover_bsd_tools_gnu_extras_and_old_bash() {
        let plain = macos_notes("/bin/zsh", &GnuTools::default());
        assert!(plain.contains("BSD versions") && plain.contains("`sed -i ''`"));
        assert!(!plain.contains("GNU versions are") && !plain.contains("3.2"));
        assert!(plain.contains("\"Pages free\" alone") && plain.ends_with("`memory_pressure` prints."));

        let gnu = GnuTools {
            unprefixed_dirs: vec!["/opt/homebrew/opt/gnu-sed/libexec/gnubin".into()],
            prefixed: vec!["gls", "gsed", "gfind"],
        };
        let full = macos_notes("/bin/bash", &gnu);
        assert!(full.contains("whatever is in /opt/homebrew/opt/gnu-sed/libexec/gnubin, ahead of"));
        assert!(full.contains("`gdate`") && full.contains("`gsed`, `gfind` and `gxargs`."));
        assert!(full.contains("bash is the 3.2"));

        // A newer bash from Homebrew is not held to 3.2.
        assert!(!macos_notes("/opt/homebrew/bin/bash", &GnuTools::default()).contains("3.2"));
    }

    #[test]
    fn only_macos_and_windows_get_platform_notes() {
        assert_eq!(platform_notes().is_some(), cfg!(any(target_os = "macos", windows)));
    }

    #[test]
    fn config_text_is_read_whatever_windows_saved_it_as() {
        let utf16: Vec<u8> =
            [0xff, 0xfe].into_iter().chain("api_key = k\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(parse_config(&decode_text(&utf16)).api_key.as_deref(), Some("k"));
        assert_eq!(parse_config(&decode_text(b"\xef\xbb\xbfapi_key = k\r\n")).api_key.as_deref(), Some("k"));
        assert_eq!(parse_config(&decode_text(b"api_key = k\n")).api_key.as_deref(), Some("k"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn detects_this_mac() {
        let started = Instant::now();
        let version = macos_version().expect("sw_vers should report a version");
        let took = started.elapsed();
        assert!(
            version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())),
            "unexpected version {version:?}"
        );
        assert_eq!(distro(), format!("macOS {version}"));
        // Shown by `cargo test -- --nocapture`, to see what Claude is told here.
        println!("sw_vers took {took:?}. system: {}, shell: {}", distro(), shell());
        println!("{}", platform_notes().unwrap());
    }

    #[test]
    fn cleans_fences_backticks_and_prompt_marker() {
        assert_eq!(clean_output("```bash\ndu -h . | sort -hr\n```"), "du -h . | sort -hr");
        assert_eq!(clean_output("```\nls -la\n```"), "ls -la");
        assert_eq!(clean_output("`ls -la`"), "ls -la");
        assert_eq!(clean_output("$ ls -la\n"), "ls -la");
        assert_eq!(clean_output("echo `date`"), "echo `date`");
        assert_eq!(clean_output("echo \"$HOME\""), "echo \"$HOME\"");
    }

    #[test]
    fn extracts_text_and_skips_thinking_blocks() {
        let response = json!({
            "stop_reason": "end_turn",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "ls -la\n"}]
        });
        assert_eq!(extract_command(&response).unwrap(), "ls -la");
    }

    #[test]
    fn refusal_and_empty_replies_are_errors() {
        let refusal = json!({"stop_reason": "refusal", "content": []});
        assert_eq!(extract_command(&refusal).unwrap_err().code, 5);
        let empty = json!({"stop_reason": "max_tokens", "content": []});
        assert!(extract_command(&empty).unwrap_err().message.contains("cut off"));
    }

    #[test]
    fn fallbacks_only_go_to_models_that_accept_them() {
        assert_eq!(request_body("claude-opus-5-5", "s", "q")["fallbacks"], json!("default"));
        assert!(request_body("claude-haiku-5-5", "s", "q").get("fallbacks").is_none());
    }

    #[test]
    fn a_rejected_optional_setting_is_dropped_once() {
        let body = request_body("claude-opus-5-5", "s", "q");
        let effort = r#"{"error":{"message":"This model does not support the effort parameter."}}"#;
        let trimmed = without_rejected_setting(&body, 400, effort).unwrap();
        assert!(trimmed.get("output_config").is_none() && trimmed.get("fallbacks").is_some());
        assert!(without_rejected_setting(&trimmed, 400, effort).is_none());

        let fallbacks = r#"{"error":{"message":"fallbacks: Extra inputs are not permitted"}}"#;
        assert!(without_rejected_setting(&body, 400, fallbacks).unwrap().get("fallbacks").is_none());

        assert!(without_rejected_setting(&body, 400, r#"{"error":{"message":"max_tokens too large"}}"#).is_none());
        assert!(without_rejected_setting(&body, 429, effort).is_none());
    }

    #[test]
    fn timing_line_reports_time_model_and_tokens() {
        let response = json!({
            "model": "claude-haiku-5-5",
            "usage": {"input_tokens": 280, "output_tokens": 12, "output_tokens_details": {"thinking_tokens": 3}}
        });
        assert_eq!(
            timing_line(&response, Duration::from_millis(512), Duration::from_millis(517)),
            "timing api_ms=512 total_ms=517 model=claude-haiku-5-5 input_tokens=280 output_tokens=12 thinking_tokens=3"
        );
    }

    #[test]
    fn system_certificate_checking_can_be_set_up() {
        assert!(tls_config().is_ok());
    }

    #[test]
    fn explains_api_errors() {
        let message = api_error_message(401, r#"{"error":{"message":"invalid x-api-key"}}"#);
        assert!(message.contains("API key was rejected") && message.contains("invalid x-api-key"));
        assert!(is_retryable(529) && is_retryable(429) && !is_retryable(400));
    }
}
