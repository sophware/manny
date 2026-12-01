# manny

Ask in plain words, get the shell command.

```console
$ manny show disk usage of each folder here, biggest first
du -h --max-depth=1 . | sort -hr
```

manny sends your request to Claude through the Anthropic API and prints one
command. It never runs anything. The command goes to stdout and errors go to
stderr, so `$(manny ...)` works in scripts.

With one line in your shell's startup file, the command is [typed onto your
prompt](#on-your-prompt) instead, ready to edit or run.

It runs on Linux and macOS, and needs a network connection and an Anthropic
API key. HTTPS certificates are checked against your system's certificate
store, so a certificate authority your machine trusts (a company proxy's, say)
is trusted here too.

## Install

manny is built with Rust, which needs a C compiler and linker:

| | |
|---|---|
| Debian, Ubuntu | `sudo apt install build-essential` |
| macOS | `xcode-select --install` |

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

After that, the command manny suggests is typed onto your next prompt:

```console
$ manny show disk usage of each folder here, biggest first
$ du -h --max-depth=1 . | sort -hr▌
```

Nothing has run yet. Press Enter to run it, edit it first, or press Ctrl+C to
drop it. Your own shell runs it, so `cd`, aliases and history work as if you
had typed it yourself.

To choose between several, ask for a number of them:

```console
$ manny -3 what is using port 8080
  1  sudo ss -ltnp 'sport = :8080'
  2  sudo lsof -i :8080
  3  sudo fuser -v 8080/tcp
Press 1-3 to choose, Enter for 1, q to cancel
```

The one you pick lands on your prompt in the same way. Asking for several
takes a little longer than asking for one.

**Ctrl+G** does the same from the prompt itself: type the request there, press
Ctrl+G, and the line becomes the command. Undo (Ctrl+_ in bash and zsh) brings
the request back.

Good to know:

- Keys you press while the answer is on its way are thrown away, so an Enter
  pressed too early cannot run a command you have not read.
- Pipes, scripts and `$(manny ...)` still get the plain command.
- bash 5 or newer puts the command on the prompt by asking the terminal a
  status question, which every common terminal and tmux answer within a
  millisecond or so. In an older bash (the `/bin/bash` on macOS is 3.2), and
  when the terminal gives no answer within a second, manny prints the
  command and adds it to history instead: press Up to get it. Ctrl+G needs
  bash 4 or newer.
- In zsh the setup also stops `?` and `*` in a request from being expanded,
  so `manny what is my ip?` works.

## Options

| | |
|---|---|
| `-m`, `--model <ID>` | Claude model to ask. Default `claude-opus-5-5`. |
| `-n`, `--choices <N>` | Ask for up to N different commands, one per line, best first. 1 to 9. `-3` is short for `-n 3`. |
| `--pick` | When there are several commands, show them as a numbered list on the terminal and print only the one chosen. The shell setup uses this. |
| `--cue` | With `--pick`: also leave a cue in the terminal's input, which the bash setup turns into the command on the prompt. Exit code 6 if the terminal gave none. |
| `--shell-init <SHELL>` | Print the setup script for `bash`, `zsh` or `fish`. |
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

## Exit codes

| code | meaning |
|---|---|
| 0 | a command was printed |
| 2 | bad usage |
| 3 | no API key |
| 4 | could not reach the API |
| 5 | the API returned an error or declined |
| 6 | a command was printed, but the terminal gave no cue for `--cue` |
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

Every push and pull request is built and tested on Linux and macOS by
`.github/workflows/ci.yml`, shell setup included.

[bench/](bench/README.md) measures manny on lxask's published evaluation sets:
how often the command is right, and how long it takes from Enter to command.
