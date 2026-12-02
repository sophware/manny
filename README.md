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

## Thanks to lxask

manny is modelled on [lxask](https://github.com/arxhr007/lxask) by Aaron
Thomas ([arxhr007](https://github.com/arxhr007)), a Linux command assistant
that runs a small model on your own machine, offline. manny does the same job
with a hosted model instead, to get fewer wrong answers, and gives up lxask's
privacy and offline use to do it. What manny takes from lxask:

- **The idea and the shape of the tool.** Ask in plain words, get one
  command, and the program never runs anything. The example at the top of
  this page is lxask's own, and the wording of this README follows its lead
  in places.
- **Ctrl+G and `--shell-init`.** Turning the words on your prompt into a
  command with Ctrl+G is lxask's feature, down to the flag that prints the
  shell setup. manny's Ctrl+G bindings for bash, zsh and fish in
  [shell/](shell/) began as lxask's scripts and were adapted to manny's
  picker; the `manny` wrapper functions beside them, which put the command
  into history or onto the prompt, are manny's own.
- **The benchmark and the quality bar.** [bench/](bench/README.md) asks manny
  the 1,297 questions in lxask's 14 published evaluation sets and has lxask's
  own judge score the answers: its sandbox, its parser for which programs a
  command runs, and the builder that writes its 160 strict tasks. `bench.py
  setup` fetches them from lxask's repository at a pinned commit; they are not
  copied here. `bench.py` does carry a port of the pass rules from lxask's
  `scripts/eval.py`, so one-line answers are judged as lxask judges its own.
  The four numbers on lxask's "How good is it" panel are what manny was built
  to beat, and every results table quotes lxask's published numbers beside
  manny's.

The rest is manny's own: the prompt, the API client, the picker, `setup` and
`update`, and the macOS and Windows support. lxask's code is under the MIT
License, Copyright (c) 2026 Aaron Thomas (arxhr007); its notice, the list of
adapted parts and the licences of the evaluation sets are in
[NOTICE](NOTICE).

## Install

On a new machine, four steps. `manny --help` lists them too.

1. A C compiler and linker, which Rust needs:

   | | |
   |---|---|
   | Debian, Ubuntu | `sudo apt install build-essential` |
   | macOS | `xcode-select --install` |
   | Windows | Microsoft's C++ build tools, which the Rust installer offers to set up. See [Windows](#windows). |

2. Rust, if you don't have it yet, with [rustup](https://rustup.rs). Open a
   new terminal afterwards.

   ```sh
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```

3. manny itself:

   ```sh
   cargo install --locked --git https://github.com/sophware/manny
   ```

   Or from a clone, to keep the source around:

   ```sh
   git clone https://github.com/sophware/manny
   cargo install --locked --path manny
   ```

4. Your startup files and API key:

   ```sh
   manny setup
   ```

   If the shell says `manny` is not found, cargo's folder is not on your
   PATH yet. Start it as `~/.cargo/bin/manny setup` and it will take care
   of that too.

### manny setup

`manny setup` checks what manny needs on this machine and gives you the
command for the first thing that is missing. It only reads your files: nothing
changes until you run the command it gives you. Run `manny setup` again
afterwards, until it says everything is set up.

```console
$ manny setup
manny setup, for bash:
  ok     manny is on your PATH
  to do  ~/.bashrc does not load manny yet
  to do  ~/.bash_profile does not load ~/.bashrc, so login shells would miss it (ssh, and every new terminal window on macOS)
  to do  no API key is saved
Step 1 of 2. This adds the missing startup lines. Run it, then open a new terminal. Then run `manny setup` again.
printf '%s\n' 'eval "$(manny --shell-init bash)"' >> ~/.bashrc && printf '%s\n' '[ -r ~/.bashrc ] && . ~/.bashrc' >> ~/.bash_profile
Copy that line and run it. Nothing has changed yet.
```

It checks:

- that `manny` is on your PATH, and adds the line that puts it there if not;
- that your shell's startup file loads the [shell setup](#on-your-prompt):
  `~/.bashrc`, `~/.zshrc` or `~/.config/fish/config.fish`;
- in bash, that your login file loads `~/.bashrc`. ssh sessions and every new
  terminal window on macOS read `~/.bash_profile` (or `~/.bash_login`, or
  `~/.profile`) and not `~/.bashrc`. bash reads only the first of those three
  that exists, so a `~/.bash_profile` hides a `~/.profile` unless it loads it.
  Setup follows that chain. When the hidden file is the one that loads
  `~/.bashrc`, it gives you the line that loads the hidden file, because what
  `~/.bashrc` relies on, such as Homebrew on your PATH, may be set up there.
  A file that is skipped is pointed out with a `note` line either way;
- that an [API key](#api-key) can be found. If not, the command it gives you
  asks for the key without showing it and saves it in
  `~/.config/manny/config`, readable only by you. The key never appears on
  the screen or in your shell's history.

Once the shell setup is loaded, you don't have to copy anything: like any
command manny suggests, these land in your history, one Up away (bash), or on
your prompt (zsh, fish).

manny works out which shell you are in from the one that started it. To set
up another, name it: `manny setup zsh`.

## Update

```console
$ manny update
git -C ~/src/manny pull --ff-only && cargo install --locked --path ~/src/manny
Press Up to edit or run it.
```

`manny update` gives you the command that updates this copy of manny, and
like `manny setup` it changes nothing itself. A copy installed from a clone
pulls that clone and installs it again, as above. A copy installed with
`cargo install --git` gets that same command again, which fetches and builds
the latest. `manny --help` shows the command as well.

Open a new terminal afterwards, so that it loads the new shell setup.

`setup` and `update` are only commands when they are the whole request.
`manny update all my packages` is a question like any other, and so is
`manny -- update`.

## API key

The first one found is used:

1. `MANNY_API_KEY`
2. `ANTHROPIC_API_KEY`
3. `api_key = ...` in `~/.config/manny/config`

`manny setup` saves a key in that file for you. By hand:

```sh
mkdir -p ~/.config/manny
printf 'api_key = sk-ant-...\n' > ~/.config/manny/config
chmod 600 ~/.config/manny/config
```

## On your prompt

[`manny setup`](#manny-setup) does this part for you. By hand, add one line
to your shell's startup file and open a new terminal:

| shell | file | line |
|---|---|---|
| bash | `~/.bashrc` | `eval "$(manny --shell-init bash)"` |
| zsh | `~/.zshrc` | `eval "$(manny --shell-init zsh)"` |
| fish | `~/.config/fish/config.fish` | `manny --shell-init fish \| source` |
| PowerShell | `$PROFILE` | `manny --shell-init powershell \| Out-String \| Invoke-Expression` |

PowerShell works like bash below, and cmd has a setup of its own. Both are
under [Windows](#windows).

In bash, your login file has to load `~/.bashrc` as well, because ssh sessions
and every new terminal window on macOS read only that file. If
`~/.bash_profile` does not do it yet, add `[ -r ~/.bashrc ] && . ~/.bashrc`
to it.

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
| `manny setup` | Check this machine and give the command for what is missing. See [manny setup](#manny-setup). |
| `manny update` | Give the command that updates manny. See [Update](#update). |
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

`manny update` works in all three and gives the command in the shell's own
form. `manny setup` does not cover PowerShell and cmd yet, so the steps for
them are below. In Git Bash it works as on Linux.

### Install on Windows

Install Rust with `rustup-init.exe` from [rustup.rs](https://rustup.rs). It
offers to install Microsoft's C++ build tools, which Rust needs. Then, in a
new terminal:

```powershell
cargo install --locked --git https://github.com/sophware/manny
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
API, and needs tmux and python3. It also runs the commands `manny setup` gives,
in a home folder made for the test.

```sh
cargo build --release && tests/prompt.sh
```

`tests/prompt_windows.py` does the same on Windows for cmd, Windows PowerShell
and PowerShell 7, each in a pseudo console. It needs the `pywinpty` and `pyte`
packages.

Every push and pull request is built and tested on Linux, macOS and Windows by
`.github/workflows/ci.yml`, shell setup included.

[bench/](bench/README.md) measures manny on [lxask](#thanks-to-lxask)'s
published evaluation sets: how often the command is right, and how long it
takes from Enter to command.
