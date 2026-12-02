# manny

Ask in plain words, get the shell command.

```console
$ manny show disk usage of each folder here, biggest first
du -h --max-depth=1 . | sort -hr
```

manny sends your request to Claude through the Anthropic API and prints one
command. It never runs anything. The command goes to stdout and errors go to
stderr, so `$(manny ...)` works in scripts.

With one line in your shell's startup file, the command is [one keypress
away](#on-your-prompt) instead, ready to edit or run.

It runs on Linux, macOS and [Windows](#windows), and needs a network connection
and an Anthropic API key. HTTPS certificates are checked against your system's certificate
store, so a certificate authority your machine trusts (a company proxy's, say)
is trusted here too.

## Install

manny is built with Rust, which needs a C compiler and linker:

| | |
|---|---|
| Debian, Ubuntu | `sudo apt install build-essential` |
| macOS | `xcode-select --install` |
| Windows | Microsoft's C++ build tools, which the Rust installer offers to set up. See [Windows](#windows). |

If you don't have Rust yet, install it with [rustup](https://rustup.rs) and
open a new terminal:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then install manny:

```sh
cargo install --git https://github.com/sophware/manny
```

Or from a clone: `cargo build --release`, then copy `target/release/manny`
somewhere on your PATH.

## API key

The first one found is used:

1. `MANNY_API_KEY`
2. `ANTHROPIC_API_KEY`
3. `api_key = ...` in `~/.config/manny/config`

```sh
mkdir -p ~/.config/manny
printf 'api_key = sk-ant-...\n' > ~/.config/manny/config
chmod 600 ~/.config/manny/config
```

## On your prompt

Add one line to your shell's startup file and open a new terminal:

| shell | file | line |
|---|---|---|
| bash | `~/.bashrc` | `eval "$(manny --shell-init bash)"` |
| zsh | `~/.zshrc` | `eval "$(manny --shell-init zsh)"` |
| fish | `~/.config/fish/config.fish` | `manny --shell-init fish \| source` |
| PowerShell | `$PROFILE` | `manny --shell-init powershell \| Out-String \| Invoke-Expression` |

PowerShell works like bash below, and cmd has a setup of its own. Both are
under [Windows](#windows).

After that, in bash the command manny suggests goes into your history, so Up
brings it to the prompt:

```console
$ manny show disk usage of each folder here, biggest first
du -h --max-depth=1 . | sort -hr
Press Up to edit or run it.
$ du -h --max-depth=1 . | sort -hr▌
```

In zsh and fish it is typed straight onto your next prompt:

```console
$ manny show disk usage of each folder here, biggest first
$ du -h --max-depth=1 . | sort -hr▌
```

Either way nothing has run yet. Press Enter to run it, edit it first, or press
Ctrl+C to drop it. Your own shell runs it, so `cd`, aliases and history work
as if you had typed it yourself.

To choose between several, ask for a number of them:

```console
$ manny -3 what is using port 8080
  1  sudo ss -ltnp 'sport = :8080'
  2  sudo lsof -i :8080
  3  sudo fuser -v 8080/tcp
Press 1-3 to choose, Enter for 1, q to cancel
```

The one you pick reaches your prompt in the same way. Asking for several
takes a little longer than asking for one.

**Ctrl+G** does the same from the prompt itself: type the request there, press
Ctrl+G, and the line becomes the command. Undo (Ctrl+_ in bash and zsh) brings
the request back.

Good to know:

- Keys you press while the answer is on its way are thrown away, so an Enter
  pressed too early cannot run a command you have not read.
- Pipes, scripts and `$(manny ...)` still get the plain command.
- bash takes the history route because filling its prompt from outside
  readline is unreliable: on macOS and with a prompt that takes a moment to
  draw, stray characters showed up. Ctrl+G needs bash 4 or newer; the
  `/bin/bash` on macOS is 3.2, Homebrew's is current.
- In zsh the setup also stops `?` and `*` in a request from being expanded,
  so `manny what is my ip?` works.

## Options

| | |
|---|---|
| `-m`, `--model <ID>` | Claude model to ask. Default `claude-opus-5-5`. |
| `-n`, `--choices <N>` | Ask for up to N different commands, one per line, best first. 1 to 9. `-3` is short for `-n 3`. |
| `--pick` | When there are several commands, show them as a numbered list on the terminal and print only the one chosen. The shell setup uses this. |
| `--fill` | Like `--pick`, but type the command onto the prompt instead of printing it. Windows only. The cmd setup uses this. |
| `--shell-init <SHELL>` | Print the setup script for `bash`, `zsh`, `fish`, `powershell` or `cmd`. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

The model can also be set with `MANNY_MODEL`, or `model = ...` in the config
file. Put `--` before a question that starts with a dash.

When a request is too vague to answer, manny prints one line starting with
`# ` that says what it needs to know.

## macOS

On a Mac, manny tells Claude the macOS version and that the standard tools
are the BSD ones, so you get `sed -i ''` and `du -d 1` rather than the GNU
forms that only work on Linux. It also checks your shell and PATH:

- The shell is taken from `SHELL`, and is assumed to be zsh when that is not
  set. With `/bin/bash`, commands stay within what bash 3.2 can run.
- GNU tools installed by Homebrew or MacPorts under their own names (`gls`,
  `gsed`, `gfind`, `ggrep`, `gawk`, `gtar`) are used when the BSD tool
  cannot do the job.
- A `gnubin` directory ahead of `/usr/bin` on your PATH makes those tools GNU
  under their usual names, and commands are written to match.
- Free memory means what the system can hand out, not the `Pages free` count
  from `vm_stat`, which macOS keeps near zero on purpose.

The API key and config file work the same as on Linux.

### zsh

zsh expands `?`, `*` and `[...]` before manny sees them, and stops with
`no matches found` when nothing matches, so `manny what is my ip?` fails.
The [shell setup](#on-your-prompt) takes care of this. Without it, quote the
question, or add this to `~/.zshrc`:

```sh
alias manny='noglob manny'
```

## Windows

manny runs in the Command Prompt (cmd), Windows PowerShell 5.1 and PowerShell
7. The three share almost no syntax, so manny finds out which one it was
started from and tells Claude, along with the Windows version:

```console
C:\> manny count the lines in data.txt
type data.txt | find /c /v ""
```

```console
PS C:\> manny count the lines in data.txt
@(Get-Content -Path data.txt).Count
```

In cmd you get cmd's own commands and the programs that come with Windows,
and a `powershell -Command "..."` line where cmd has no good way to do the
job. Windows PowerShell 5.1 gets nothing that only PowerShell 7 has, such as
`&&`. Started from Git Bash, manny answers in bash.

If it ever picks the wrong shell, name it: set `MANNY_SHELL` to `cmd`,
`powershell` (5.1), `pwsh` (7) or `bash`.

### Install on Windows

Install Rust with `rustup-init.exe` from [rustup.rs](https://rustup.rs). It
offers to install Microsoft's C++ build tools, which Rust needs. Then, in a
new terminal:

```powershell
cargo install --git https://github.com/sophware/manny
```

### API key on Windows

The environment variables work as everywhere else. The config file is
`%APPDATA%\manny\config`. In PowerShell:

```powershell
New-Item -ItemType Directory -Force "$env:APPDATA\manny" | Out-Null
Set-Content "$env:APPDATA\manny\config" 'api_key = sk-ant-...'
```

In cmd:

```bat
mkdir "%APPDATA%\manny"
echo api_key = sk-ant-...> "%APPDATA%\manny\config"
```

### PowerShell setup

Add one line to your profile and open a new window:

```powershell
if (-not (Test-Path $PROFILE)) { New-Item -ItemType File -Force $PROFILE | Out-Null }
Add-Content $PROFILE 'manny --shell-init powershell | Out-String | Invoke-Expression'
```

Windows PowerShell and PowerShell 7 each have their own profile, so do it in
each one you use. Windows PowerShell only loads a profile once scripts are
allowed: `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`.

After that it works as in bash. The command goes into your history, so Up
brings it to the prompt, and **Ctrl+G** turns the words on your prompt into a
command:

```console
PS C:\> manny count the lines in data.txt
@(Get-Content -Path data.txt).Count
Press Up to edit or run it.
PS C:\> @(Get-Content -Path data.txt).Count▌
```

### cmd setup

cmd has no startup file and no history a program can add to. Run this once
instead:

```bat
reg add "HKCU\Software\Microsoft\Command Processor" /v AutoRun /d "doskey manny=manny.exe --fill $*" /f
```

Every Command Prompt opened after that types the command onto your next
prompt, as zsh and fish do:

```console
C:\> manny count the lines in data.txt
C:\> type data.txt | find /c /v ""▌
```

Nothing has run yet. Press Enter to run it, edit it first, or press Esc to
drop it. Batch files and pipes still get the plain command. There is no
Ctrl+G in cmd.

That `reg add` replaces an AutoRun value that is already there. Check first
with `reg query "HKCU\Software\Microsoft\Command Processor" /v AutoRun`, and if
it shows one, put it in front of the `doskey` part with ` & ` between the two.

## Exit codes

| code | meaning |
|---|---|
| 0 | a command was printed |
| 2 | bad usage |
| 3 | no API key |
| 4 | could not reach the API |
| 5 | the API returned an error or declined |
| 130 | you left the list of choices without picking one |

## How long did that take

```console
$ MANNY_TIMING=1 manny count the lines in data.txt
manny: timing api_ms=452 total_ms=453 model=claude-opus-5-5 input_tokens=285 output_tokens=10 thinking_tokens=0
wc -l data.txt
```

The extra line goes to stderr. `model` is the model that answered.

## Development

```sh
cargo test
```

`MANNY_BASE_URL` points manny at a different API host, which is how the
request path is tested against a local mock server.

`tests/prompt.sh` checks the [shell setup](#on-your-prompt) in real bash, zsh
and fish sessions: it drives each one inside tmux against a stand-in for the
API, and needs tmux and python3.

```sh
cargo build --release && tests/prompt.sh
```

`tests/prompt_windows.py` does the same on Windows for cmd, Windows PowerShell
and PowerShell 7, each in a pseudo console. It needs the `pywinpty` and `pyte`
packages.

Every push and pull request is built and tested on Linux, macOS and Windows by
`.github/workflows/ci.yml`, shell setup included.

[bench/](bench/README.md) measures manny on lxask's published evaluation sets:
how often the command is right, and how long it takes from Enter to command.
