# manny

Ask in plain words, get the shell command.

```console
$ manny show disk usage of each folder here, biggest first
du -h --max-depth=1 . | sort -hr
```

manny sends your request to Claude through the Anthropic API and prints one
command. It never runs anything. The command goes to stdout and errors go to
stderr, so `$(manny ...)` works in scripts.

It needs a network connection and an Anthropic API key. HTTPS certificates are
checked against your system's certificate store, so a certificate authority your
machine trusts (a company proxy's, say) is trusted here too.

## Install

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

## Options

| | |
|---|---|
| `-m`, `--model <ID>` | Claude model to ask. Default `claude-opus-5-5`. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

The model can also be set with `MANNY_MODEL`, or `model = ...` in the config
file. Put `--` before a question that starts with a dash.

When a request is too vague to answer, manny prints one line starting with
`# ` that says what it needs to know.

## Exit codes

| code | meaning |
|---|---|
| 0 | a command was printed |
| 2 | bad usage |
| 3 | no API key |
| 4 | could not reach the API |
| 5 | the API returned an error or declined |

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

[bench/](bench/README.md) measures manny on lxask's published evaluation sets:
how often the command is right, and how long it takes from Enter to command.
