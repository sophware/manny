//! manny: ask in plain words, get the shell command.
//!
//! One request to the Anthropic Messages API per question. The command goes
//! to stdout and everything else to stderr, so `$(manny ...)` is safe to use.

use std::env;
use std::ffi::OsStr;
use std::fs;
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

const HELP: &str = "\
manny: ask in plain words, get the shell command

USAGE:
    manny [OPTIONS] <what you want to do>

EXAMPLE:
    manny show disk usage of each folder here, biggest first

OPTIONS:
    -m, --model <ID>   Claude model to ask (default: claude-opus-5-5)
    -h, --help         Show this help
    -V, --version      Show the version

API KEY (first one found wins):
    MANNY_API_KEY, then ANTHROPIC_API_KEY, then `api_key = ...` in
    ~/.config/manny/config

The config file may also set `model = ...`. MANNY_MODEL overrides it.
MANNY_TIMING=1 also prints how long the answer took and what it used.
manny only prints commands. It never runs them.";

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

fn config_path() -> Option<PathBuf> {
    let base = match env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("manny").join("config"))
}

fn load_config() -> Config {
    config_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| parse_config(&text))
        .unwrap_or_default()
}

fn env_nonempty(name: &str) -> Option<String> {
    env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[derive(Debug, PartialEq)]
enum Invocation {
    Help,
    Version,
    Ask { question: String, model: Option<String> },
}

fn parse_args(args: &[String]) -> Result<Invocation, Failure> {
    let mut model = None;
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
            return Ok(Invocation::Help);
        } else if arg == "-V" || arg == "--version" {
            return Ok(Invocation::Version);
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
    let question = words.join(" ").trim().to_string();
    if question.is_empty() {
        return Err(Failure::usage("nothing to ask. Try: manny find files bigger than 1GB in my home folder"));
    }
    Ok(Invocation::Ask { question, model })
}

/// The system's name, so answers use the right package manager, paths and
/// flags: the distribution from /etc/os-release on Linux, or macOS and its
/// version.
fn distro() -> String {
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
    notes
}

/// Notes for the system prompt that only apply on some systems.
fn platform_notes() -> Option<String> {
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
    let summary = match status {
        401 => "the API key was rejected. Check MANNY_API_KEY or ~/.config/manny/config",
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

fn ask(question: &str, model: &str, api_key: &str, base_url: &str, started: Instant) -> Result<String, Failure> {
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

fn run() -> Result<(), Failure> {
    let started = Instant::now();
    let args: Vec<String> = env::args().skip(1).collect();
    let (question, model_flag) = match parse_args(&args)? {
        Invocation::Help => {
            println!("{HELP}");
            return Ok(());
        }
        Invocation::Version => {
            println!("manny {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Invocation::Ask { question, model } => (question, model),
    };

    let config = load_config();
    let api_key = env_nonempty("MANNY_API_KEY")
        .or_else(|| env_nonempty("ANTHROPIC_API_KEY"))
        .or(config.api_key)
        .ok_or_else(|| {
            Failure::config(
                "no API key found. Set MANNY_API_KEY, or put `api_key = ...` in ~/.config/manny/config",
            )
        })?;
    let model = model_flag
        .or_else(|| env_nonempty("MANNY_MODEL"))
        .or(config.model)
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());
    let base_url = env_nonempty("MANNY_BASE_URL").unwrap_or_else(|| DEFAULT_BASE_URL.to_string());

    let command = ask(&question, &model, &api_key, &base_url, started)?;
    println!("{command}");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("manny: {}", failure.message);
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

    #[test]
    fn joins_words_into_one_question() {
        let parsed = parse_args(&args(&["list", "open", "ports"])).unwrap();
        assert_eq!(parsed, Invocation::Ask { question: "list open ports".into(), model: None });
    }

    #[test]
    fn reads_model_flag_in_both_forms() {
        for form in [&["-m", "claude-haiku-5-5", "hi"][..], &["--model=claude-haiku-5-5", "hi"][..]] {
            let parsed = parse_args(&args(form)).unwrap();
            assert_eq!(
                parsed,
                Invocation::Ask { question: "hi".into(), model: Some("claude-haiku-5-5".into()) }
            );
        }
    }

    #[test]
    fn double_dash_allows_a_question_starting_with_a_dash() {
        let parsed = parse_args(&args(&["--", "-rf", "what does it mean"])).unwrap();
        assert_eq!(parsed, Invocation::Ask { question: "-rf what does it mean".into(), model: None });
    }

    #[test]
    fn rejects_empty_question_and_unknown_options() {
        assert_eq!(parse_args(&args(&[])).unwrap_err().code, 2);
        assert_eq!(parse_args(&args(&["--nope", "x"])).unwrap_err().code, 2);
        assert_eq!(parse_args(&args(&["hi", "--model"])).unwrap_err().code, 2);
    }

    #[test]
    fn parses_config_lines() {
        let config = parse_config("# comment\napi_key = \"sk-test\"\n\nmodel=claude-sonnet-5-5\nother = 1\nbroken\n");
        assert_eq!(
            config,
            Config { api_key: Some("sk-test".into()), model: Some("claude-sonnet-5-5".into()) }
        );
    }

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
    fn only_macos_gets_platform_notes() {
        assert_eq!(platform_notes().is_some(), cfg!(target_os = "macos"));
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
