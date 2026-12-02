//! What manny needs to know on Windows: which version it is, which shell it
//! was started from, and what to tell Claude about writing commands there.
//!
//! Everything but the system calls is plain text handling, so it is built
//! and tested on every system.

use std::env;
use std::path::Path;
use std::sync::OnceLock;

use crate::setup::INSTALL;

/// Programs that are shells, by file name without `.exe`.
const SHELLS: [&str; 10] = ["cmd", "powershell", "pwsh", "bash", "sh", "zsh", "fish", "nu", "elvish", "xonsh"];

/// The shell assumed when none of the programs manny was started from is one.
/// Windows PowerShell is on every Windows machine, and what is written for it
/// also runs in PowerShell 7.
const DEFAULT_SHELL: &str = "powershell";

/// `C:\Windows\System32\cmd.exe` and `/usr/bin/bash` both name a shell; this
/// is the `cmd` and the `bash`.
fn program_name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path).trim().to_lowercase();
    file.strip_suffix(".exe").unwrap_or(&file).to_string()
}

/// The first shell among the programs manny was started from, nearest first.
/// `cargo run` or a script runner in between is skipped.
fn shell_among(ancestors: &[String]) -> Option<String> {
    ancestors.iter().map(|path| program_name(path)).find(|name| SHELLS.contains(&name.as_str()))
}

fn choose_shell(chosen: Option<&str>, ancestors: &[String], unix_shell: Option<&str>) -> String {
    chosen
        .map(program_name)
        .or_else(|| shell_among(ancestors))
        // Git Bash and its relatives set SHELL, as a Unix system does.
        .or_else(|| unix_shell.map(program_name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT_SHELL.to_string())
}

/// The shell manny was started from, as a short name such as `cmd`,
/// `powershell` (Windows PowerShell 5.1) or `pwsh` (PowerShell 7).
/// MANNY_SHELL overrides what is found.
pub fn shell_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let chosen = env::var("MANNY_SHELL").ok().filter(|name| !name.trim().is_empty());
        // Looking at the running programs takes a moment, so it is skipped
        // when the answer is already given.
        let ancestors = if chosen.is_some() { Vec::new() } else { sys::ancestors() };
        choose_shell(chosen.as_deref(), &ancestors, env::var("SHELL").ok().as_deref())
    })
}

/// How the shell is named to Claude.
pub fn shell_label(name: &str) -> String {
    match name {
        "cmd" => "cmd.exe, the Windows Command Prompt".to_string(),
        "powershell" => "Windows PowerShell 5.1".to_string(),
        "pwsh" => "PowerShell 7".to_string(),
        "bash" | "sh" | "zsh" | "fish" => format!("{name}, in Git Bash or a similar Unix-style environment"),
        other => other.to_string(),
    }
}

fn version_name(major: u32, build: u32, workstation: bool) -> String {
    let name = match (major, workstation, build) {
        (..=9, _, _) => "Windows",
        (_, true, 22000..) => "Windows 11",
        (_, true, _) => "Windows 10",
        (_, false, 26100..) => "Windows Server 2025",
        (_, false, 20348..) => "Windows Server 2022",
        (_, false, 17763..) => "Windows Server 2019",
        (_, false, _) => "Windows Server 2016",
    };
    format!("{name} (build {build})")
}

/// The system's name, such as `Windows 11 (build 26100)`.
pub fn system_name() -> String {
    match sys::version() {
        Some((major, build, workstation)) => version_name(major, build, workstation),
        None => "Windows".to_string(),
    }
}

/// What Claude needs to know to write commands that work on Windows, where
/// the three common shells share almost no syntax and the Unix tools that
/// most examples of shell commands use are missing.
pub fn notes(shell: &str) -> String {
    let mut notes = String::from(match shell {
        "cmd" => {
            "Write the command for cmd.exe, exactly as it would be typed at the Command Prompt: \
cmd's own commands and the programs that come with Windows, such as `dir`, `findstr`, `where`, \
`robocopy`, `tasklist`, `netstat`, `curl` and `tar`. It is not PowerShell and not a Unix shell, \
so no cmdlets, and no `ls`, `grep`, `cat` or `rm`. Join steps with `&&` or `&`, never with `;`. \
Nothing here is in a batch file, so a `for` variable is written `%i`, not `%%i`. Where cmd has \
no reasonable way to do the job, hand it to PowerShell in the same line, as \
`powershell -NoProfile -Command \"...\"` with single quotes inside the double quotes."
        }
        "powershell" => {
            "Write the command for Windows PowerShell 5.1: cmdlets and the parameters they \
document, not cmd syntax and not Unix tools. Version 5.1 has no `&&`, `||`, `? :` or `??`, so \
join steps with `;`, or with `if ($?) { ... }` when a step must only run after the one before \
it worked. `curl` and `wget` are aliases of Invoke-WebRequest there, so the real curl is \
`curl.exe`."
        }
        "pwsh" => {
            "Write the command for PowerShell 7: cmdlets and the parameters they document, not \
cmd syntax and not Unix tools. `&&` and `||` work in this version, as does `;`."
        }
        "bash" | "sh" | "zsh" | "fish" => {
            "They are in a Unix-style shell on Windows, such as Git Bash, so write for that \
shell and the tools it brings (the GNU coreutils, grep, sed, awk and find). Windows programs \
can be called from it too, and drives are `/c/`, `/d/` and so on."
        }
        _ => "Write the command for that shell, as it runs on Windows.",
    });
    notes.push_str(
        " `wmic` is no longer part of Windows, so do not use it. A path with a space in it goes in \
double quotes.",
    );
    notes
}

/// A word cmd or PowerShell reads back as exactly `text`. cmd is given
/// double quotes and PowerShell single ones, inside which nothing is special.
fn quote(shell: &str, text: &str) -> String {
    let plain = !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || r"_-./:\+=,".contains(c));
    if plain {
        text.to_string()
    } else if shell == "cmd" {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "''"))
    }
}

/// The command that brings this copy of manny up to date, for cmd or
/// PowerShell. None for any other shell, which gets the Unix form.
pub fn update_command(shell: &str) -> Option<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    update_command_for(shell, source, source.join(".git").exists())
}

fn update_command_for(shell: &str, source: &Path, is_clone: bool) -> Option<String> {
    if !matches!(shell, "cmd" | "powershell" | "pwsh") {
        return None;
    }
    let folder = source.to_string_lossy();
    // `cargo install --git` builds in a checkout that cargo keeps for itself,
    // which is not a place to pull into.
    let cargos_own = folder.replace('\\', "/").contains("/git/checkouts/");
    if !is_clone || cargos_own {
        return Some(INSTALL.to_string());
    }
    let folder = quote(shell, &folder);
    Some(if shell == "cmd" {
        format!("git -C {folder} pull --ff-only && cargo install --locked --path {folder}")
    } else {
        // `&&` came with PowerShell 7. This runs in 5.1 as well.
        format!("git -C {folder} pull --ff-only; if ($?) {{ cargo install --locked --path {folder} }}")
    })
}

#[cfg(windows)]
mod sys {
    use std::collections::HashMap;
    use std::mem;

    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOEXW;

    /// `wProductType` of a desktop edition, as opposed to a server.
    const WORKSTATION: u8 = 1;
    /// How far up to look for a shell. Deep enough for a build tool or two
    /// in between, and an end to the walk if process ids ever form a loop.
    const MAX_ANCESTORS: usize = 8;

    /// Major version, build number, and whether this is a desktop edition.
    pub fn version() -> Option<(u32, u32, bool)> {
        // SAFETY: the struct is plain numbers, for which all zeros is valid.
        let mut info: OSVERSIONINFOEXW = unsafe { mem::zeroed() };
        info.dwOSVersionInfoSize = mem::size_of::<OSVERSIONINFOEXW>() as u32;
        // RtlGetVersion reports the real version. GetVersionEx answers with
        // whatever the program's manifest claims to support.
        // SAFETY: the size field says which of the two layouts this is, and
        // the pointer is valid for all of it.
        let status = unsafe { RtlGetVersion((&mut info as *mut OSVERSIONINFOEXW).cast()) };
        (status == 0).then_some((info.dwMajorVersion, info.dwBuildNumber, info.wProductType == WORKSTATION))
    }

    /// File names of the programs this one was started from: parent first,
    /// then its parent, and so on.
    pub fn ancestors() -> Vec<String> {
        // SAFETY: a snapshot of the process list needs no pointers from us.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut processes: HashMap<u32, (u32, String)> = HashMap::new();
        // SAFETY: the struct is numbers and a character array, for which all
        // zeros is valid.
        let mut entry: PROCESSENTRY32W = unsafe { mem::zeroed() };
        entry.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `snapshot` is open and `entry` has its size filled in.
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
        while more != 0 {
            let name = &entry.szExeFile;
            let length = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
            processes
                .insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&name[..length])));
            // SAFETY: as for Process32FirstW.
            more = unsafe { Process32NextW(snapshot, &mut entry) };
        }
        // SAFETY: `snapshot` is open and not used again.
        unsafe { CloseHandle(snapshot) };

        let mut names = Vec::new();
        let mut id = std::process::id();
        while names.len() < MAX_ANCESTORS {
            let Some(&(parent, _)) = processes.get(&id) else { break };
            let Some((_, name)) = processes.get(&parent) else { break };
            names.push(name.clone());
            id = parent;
        }
        names
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn version() -> Option<(u32, u32, bool)> {
        None
    }

    pub fn ancestors() -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn program_names_lose_folder_case_and_extension() {
        assert_eq!(program_name(r"C:\Windows\System32\cmd.exe"), "cmd");
        assert_eq!(program_name("PowerShell.EXE"), "powershell");
        assert_eq!(program_name("/usr/bin/bash"), "bash");
        assert_eq!(program_name("pwsh"), "pwsh");
    }

    #[test]
    fn the_nearest_shell_is_the_one() {
        // A build tool between the shell and manny is looked past.
        assert_eq!(shell_among(&names(&["cargo.exe", "pwsh.exe", "WindowsTerminal.exe"])), Some("pwsh".into()));
        // cmd started from PowerShell is cmd.
        assert_eq!(shell_among(&names(&["cmd.exe", "powershell.exe", "explorer.exe"])), Some("cmd".into()));
        assert_eq!(shell_among(&names(&["explorer.exe"])), None);
    }

    #[test]
    fn the_shell_is_what_was_asked_for_then_found_then_assumed() {
        let found = names(&["cmd.exe"]);
        assert_eq!(choose_shell(Some("pwsh.exe"), &found, Some("/usr/bin/bash")), "pwsh");
        assert_eq!(choose_shell(None, &found, Some("/usr/bin/bash")), "cmd");
        assert_eq!(choose_shell(None, &[], Some("/usr/bin/bash")), "bash");
        assert_eq!(choose_shell(None, &[], None), "powershell");
    }

    #[test]
    fn windows_versions_get_their_names() {
        assert_eq!(version_name(10, 26100, true), "Windows 11 (build 26100)");
        assert_eq!(version_name(10, 19045, true), "Windows 10 (build 19045)");
        assert_eq!(version_name(10, 26100, false), "Windows Server 2025 (build 26100)");
        assert_eq!(version_name(10, 20348, false), "Windows Server 2022 (build 20348)");
        assert_eq!(version_name(6, 9600, true), "Windows (build 9600)");
    }

    #[test]
    fn each_shell_gets_its_own_rules() {
        let cmd = notes("cmd");
        assert!(cmd.contains("never with `;`") && cmd.contains("`%i`, not `%%i`"));
        let old = notes("powershell");
        assert!(old.contains("5.1 has no `&&`") && old.contains("`curl.exe`"));
        let new = notes("pwsh");
        assert!(new.contains("`&&` and `||` work") && !new.contains("curl.exe"));
        assert!(notes("bash").contains("Git Bash"));
        for shell in ["cmd", "powershell", "pwsh", "bash", "nu"] {
            assert!(notes(shell).ends_with("goes in double quotes."), "{shell}");
            assert!(notes(shell).contains("`wmic` is no longer part of Windows"), "{shell}");
        }
        assert_eq!(shell_label("cmd"), "cmd.exe, the Windows Command Prompt");
        assert_eq!(shell_label("powershell"), "Windows PowerShell 5.1");
        assert_eq!(shell_label("nu"), "nu");
    }

    #[test]
    fn the_update_command_suits_the_shell() {
        let clone = Path::new(r"C:\Users\sam\src\manny");
        assert_eq!(
            update_command_for("cmd", clone, true).unwrap(),
            r"git -C C:\Users\sam\src\manny pull --ff-only && cargo install --locked --path C:\Users\sam\src\manny"
        );
        assert_eq!(
            update_command_for("powershell", clone, true).unwrap(),
            r"git -C C:\Users\sam\src\manny pull --ff-only; if ($?) { cargo install --locked --path C:\Users\sam\src\manny }"
        );
        assert_eq!(update_command_for("pwsh", clone, true), update_command_for("powershell", clone, true));
        // A folder with a space in its name is quoted the shell's own way.
        let spaced = Path::new(r"C:\Users\Sam Smith\manny");
        assert!(update_command_for("cmd", spaced, true).unwrap().starts_with("git -C \"C:\\Users\\Sam Smith\\manny\" pull"));
        assert!(update_command_for("pwsh", spaced, true).unwrap().starts_with(r"git -C 'C:\Users\Sam Smith\manny' pull"));
        assert_eq!(quote("powershell", "it's"), "'it''s'");
        // Built by `cargo install --git`, or from a clone that is gone.
        let cargos = Path::new(r"C:\Users\sam\.cargo\git\checkouts\manny-1a2b3c\4d5e6f7");
        assert_eq!(update_command_for("cmd", cargos, true).unwrap(), INSTALL);
        assert_eq!(update_command_for("pwsh", clone, false).unwrap(), INSTALL);
        // Git Bash gets the Unix form.
        assert_eq!(update_command_for("bash", clone, true), None);
    }

    #[cfg(windows)]
    #[test]
    fn detects_this_windows() {
        let (major, build, _) = sys::version().expect("Windows should report its version");
        assert!(major >= 10 && build > 0, "unexpected version {major}, build {build}");
        // The test was started by cargo, which something else started.
        assert!(!sys::ancestors().is_empty());
        // Shown by `cargo test -- --nocapture`, to see what Claude is told here.
        println!("system: {}, started from: {:?}, shell: {}", system_name(), sys::ancestors(), shell_name());
    }
}
