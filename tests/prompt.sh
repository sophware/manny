#!/usr/bin/env bash
# Checks the shell setup in real interactive shells: that a suggested command
# reaches the prompt (typed onto it in zsh and fish, one Up away in bash), that
# it does not run until Enter is pressed, and that pipes still get plain output.
# `manny update` and `manny setup` hand their commands over the same way, and
# the setup commands are run for real, in a home folder made for the test.
#
# Each shell runs inside tmux and talks to tests/mock_api.py instead of the
# real API. Needs tmux and python3, and tests whichever of bash, zsh and fish
# are installed.
#
#     cargo build --release && tests/prompt.sh [shell...]
#
# A shell is a name or a path, such as `zsh` or `/bin/bash`. MANNY_BIN points
# the test at a different manny binary.

set -u
here=$(cd "$(dirname "$0")" && pwd)
manny=${MANNY_BIN:-$here/../target/release/manny}
[[ -x $manny ]] || { echo "no manny binary at $manny. Run: cargo build --release" >&2; exit 2; }
for tool in tmux python3; do
    command -v "$tool" >/dev/null || { echo "$tool is needed for this test" >&2; exit 2; }
done

work=$(mktemp -d)
mkdir -p "$work/bin" "$work/home" "$work/cwd"
cp "$manny" "$work/bin/manny"
tmux=(tmux -L "manny-test-$$" -f /dev/null)
cleanup() {
    "${tmux[@]}" kill-server 2>/dev/null
    [[ -n ${mock_pid:-} ]] && kill "$mock_pid" 2>/dev/null
    rm -rf "$work"
}
trap cleanup EXIT

python3 "$here/mock_api.py" "$work/port" &
mock_pid=$!
for _ in $(seq 50); do [[ -s $work/port ]] && break; sleep 0.1; done
[[ -s $work/port ]] || { echo "the mock API did not start" >&2; exit 2; }

prompt='READY> '
failures=0
shell_name=

keys() { "${tmux[@]}" send-keys -t t "$@"; }

# The screen without trailing blank lines.
screen() {
    "${tmux[@]}" capture-pane -t t -p | sed -e 's/[[:space:]]*$//' |
        awk 'NF { last = NR } { line[NR] = $0 } END { for (i = 1; i <= last; i++) print line[i] }'
}

# Waits until the last line of the screen is exactly $2.
last_line() {
    local what=$1 want=$2 got=
    for _ in $(seq 60); do
        got=$(screen | tail -n 1)
        [[ $got == "$want" ]] && { echo "  ok    $what"; return 0; }
        sleep 0.1
    done
    echo "  FAIL  $what"
    echo "        wanted the last line to be: $want"
    screen | sed 's/^/        | /'
    failures=$((failures + 1))
    return 1
}

# Checks that a whole line equal to $2 is on the screen, or with "no" that it is not.
line() {
    local what=$1 want=$2 expect=${3:-yes} found=no
    screen | grep -qxF -- "$want" && found=yes
    if [[ $found == "$expect" ]]; then
        echo "  ok    $what"
    else
        echo "  FAIL  $what"
        echo "        line \"$want\" on screen: $found, wanted: $expect"
        screen | sed 's/^/        | /'
        failures=$((failures + 1))
    fi
}

# Checks that $2 appears nowhere on the screen.
nowhere() {
    if screen | grep -qF -- "$2"; then
        echo "  FAIL  $1"
        screen | sed 's/^/        | /'
        failures=$((failures + 1))
    else
        echo "  ok    $1"
    fi
}

# Checks something outside the terminal: the rest of the line is a command
# that must succeed.
check() {
    local what=$1
    shift
    if "$@"; then
        echo "  ok    $what"
    else
        echo "  FAIL  $what"
        echo "        failed: $*"
        failures=$((failures + 1))
    fi
}
has_line() { grep -qxF -- "$2" "$1" 2>/dev/null; }
lacks_line() { ! has_line "$@"; }
only_mine() { [[ $(ls -l "$1" | cut -c1-10) == -rw------- ]]; }

fresh() {
    keys C-c
    keys C-u
    keys "clear" Enter
    last_line "$1" "${prompt% }" >/dev/null || echo "  FAIL  could not get a clean prompt before: $1"
}

start_shell() {
    local command setup
    case $shell_name in
        bash) command="$1 --norc --noprofile"
              setup="PS1='$prompt'; alias myalias='echo alias ran in \$PWD'; eval \"\$(manny --shell-init bash)\"" ;;
        zsh)  command="$1 -f"
              setup="PS1='$prompt'; alias myalias='echo alias ran in \$PWD'; eval \"\$(manny --shell-init zsh)\"" ;;
        fish) command="$1 --no-config"
              # Without this, fish's guess at how a path goes on is on the screen too.
              setup="function fish_prompt; echo -n '$prompt'; end; set -g fish_autosuggestion_enabled 0; alias myalias='echo alias ran in \$PWD'; manny --shell-init fish | source" ;;
    esac
    "${tmux[@]}" kill-server 2>/dev/null
    # Each shell starts in an empty home folder, for `manny setup` to fill.
    rm -rf "$work/home"
    mkdir -p "$work/home"
    # Wide enough for the longest setup command to stay on one line.
    "${tmux[@]}" new-session -d -s t -x 250 -y 30 -c "$work/cwd" \
        "env -u XDG_CONFIG_HOME -u ZDOTDIR -u ANTHROPIC_API_KEY PATH='$work/bin':\"\$PATH\" HOME='$work/home' \
TERM=xterm-256color MANNY_API_KEY=test MANNY_BASE_URL=http://127.0.0.1:$(cat "$work/port") $command"
    sleep 1
    keys "$setup" Enter
    sleep 0.5
}

# What the prompt looks like with a command waiting on it.
filled() { printf '%s%s' "$prompt" "$1"; }

# zsh and fish type the command onto the prompt.
run_checks() {
    local status_var='$?'
    [[ $shell_name == fish ]] && status_var='$status'

    fresh "one command"
    keys "manny show disk usage" Enter
    last_line "one command lands on the prompt" "$(filled 'echo asked: show disk usage')"
    line "and has not run" "asked: show disk usage" no
    keys Enter
    last_line "Enter leaves a new prompt" "${prompt% }"
    line "Enter runs it" "asked: show disk usage"

    fresh "choosing"
    keys "manny -3 list things" Enter
    last_line "three commands are listed" "Press 1-3 to choose, Enter for 1, q to cancel"
    keys 2
    last_line "pressing 2 puts the second on the prompt" "$(filled "echo second 'choice'")"
    line "and it has not run" "second choice" no

    fresh "cancelling"
    keys "manny -3 list things" Enter
    last_line "three commands are listed again" "Press 1-3 to choose, Enter for 1, q to cancel"
    keys q
    last_line "q leaves an empty prompt" "${prompt% }"
    keys "echo status=$status_var" Enter
    last_line "a new prompt after the status" "${prompt% }"
    line "q exits with 130" "status=130"

    fresh "typing ahead"
    keys "manny slow thing" Enter Enter Enter
    sleep 2
    last_line "Enter pressed early is thrown away" "$(filled 'echo asked: slow thing')"
    line "so nothing ran" "asked: slow thing" no

    fresh "a question back"
    keys "manny vague" Enter
    last_line "a question back leaves the prompt empty" "${prompt% }"
    line "and is shown" "manny: Which folder do you mean?"

    fresh "pipes"
    keys "manny piped | cat" Enter
    last_line "a pipe leaves the prompt empty" "${prompt% }"
    line "and gets the plain command" "echo asked: piped"

    fresh "Ctrl+G"
    keys "count the files"
    keys C-g
    last_line "Ctrl+G turns the line into the command" "$(filled 'echo asked: count the files')"
    line "and it has not run" "asked: count the files" no

    fresh "own shell"
    keys "manny cdtmp" Enter
    last_line "a cd and an alias land on the prompt" "$(filled 'cd /tmp && myalias')"
    keys Enter
    last_line "a new prompt after running it" "${prompt% }"
    line "your own shell runs it, alias and all" "alias ran in /tmp"

    fresh "update"
    keys "manny update" Enter
    last_line "the update command lands on the prompt" "$(filled "$update_command")"

    local rc=.zshrc init='eval "$(manny --shell-init zsh)"' forget_key='unset MANNY_API_KEY'
    local add_line="printf '%s\\n' '$init' >> ~/$rc"
    local save_key="(mkdir -p ~/.config/manny && cd ~/.config/manny && touch config && chmod 600 config && \
read -rs 'key?Anthropic API key: ' && echo && printf 'api_key = %s\\n' \"\$key\" >> config)"
    if [[ $shell_name == fish ]]; then
        rc=.config/fish/config.fish init='manny --shell-init fish | source' forget_key='set -e MANNY_API_KEY'
        add_line="printf '%s\\n' '$init' >> ~/$rc"
        # fish may not have made its own folder yet.
        [[ -d $work/home/.config/fish ]] || add_line="mkdir -p ~/.config/fish && $add_line"
        save_key="begin; mkdir -p ~/.config/manny && touch ~/.config/manny/config && chmod 600 ~/.config/manny/config && \
read -s -l -P 'Anthropic API key: ' key && printf 'api_key = %s\\n' \$key >> ~/.config/manny/config; end"
    fi

    fresh "setup"
    keys "manny setup" Enter
    last_line "setup puts the command for the startup line on the prompt" "$(filled "$add_line")"
    line "after saying what it found" "  to do  ~/$rc does not load manny yet"
    line "the key in the environment counts" "  ok     API key found in the environment variable MANNY_API_KEY"
    # The file itself may be there already: fish 4 makes one when it first starts.
    check "nothing has changed yet" lacks_line "$work/home/$rc" "$init"
    keys Enter
    last_line "Enter leaves a new prompt" "${prompt% }"
    check "Enter adds the line to the startup file" has_line "$work/home/$rc" "$init"
    keys "manny setup" Enter
    last_line "setup again leaves the prompt empty" "${prompt% }"
    line "and says everything is set up" "Everything is set up."

    fresh "saving a key"
    keys "$forget_key" Enter
    keys "manny setup" Enter
    last_line "without a key, setup puts the command that asks for one on the prompt" "$(filled "$save_key")"
    keys Enter
    last_line "Enter asks for the key" "Anthropic API key:"
    keys "sk-ant-made-up" Enter
    last_line "a new prompt after the key" "${prompt% }"
    nowhere "the key is not shown" "sk-ant-made-up"
    check "the key is saved" has_line "$work/home/.config/manny/config" "api_key = sk-ant-made-up"
    check "in a file only you can read" only_mine "$work/home/.config/manny/config"
    keys "manny setup" Enter
    last_line "setup again leaves the prompt empty" "${prompt% }"
    line "and finds the saved key" "  ok     API key found in ~/.config/manny/config"
}

# bash prints the command and adds it to history, one Up away.
run_bash_checks() {
    fresh "one command"
    keys "manny show disk usage" Enter
    last_line "a new prompt follows" "${prompt% }"
    line "the command is printed" "echo asked: show disk usage"
    line "with the hint" "Press Up to edit or run it."
    line "and has not run" "asked: show disk usage" no
    keys Up
    last_line "Up brings it to the prompt" "$(filled 'echo asked: show disk usage')"
    keys Enter
    last_line "Enter leaves a new prompt" "${prompt% }"
    line "Enter runs it" "asked: show disk usage"

    fresh "choosing"
    keys "manny -3 list things" Enter
    last_line "three commands are listed" "Press 1-3 to choose, Enter for 1, q to cancel"
    keys 2
    last_line "pressing 2 gives a new prompt" "${prompt% }"
    line "the second is printed" "echo second 'choice'"
    line "and has not run" "second choice" no
    keys Up
    last_line "Up brings the second to the prompt" "$(filled "echo second 'choice'")"

    fresh "cancelling"
    keys "manny -3 list things" Enter
    last_line "three commands are listed again" "Press 1-3 to choose, Enter for 1, q to cancel"
    keys q
    last_line "q leaves an empty prompt" "${prompt% }"
    keys 'echo status=$?' Enter
    last_line "a new prompt after the status" "${prompt% }"
    line "q exits with 130" "status=130"

    fresh "typing ahead"
    keys "manny slow thing" Enter Enter Enter
    sleep 2
    last_line "Enter pressed early leaves an empty prompt" "${prompt% }"
    line "the command is printed" "echo asked: slow thing"
    line "and nothing ran" "asked: slow thing" no

    fresh "a question back"
    keys "manny vague" Enter
    last_line "a question back leaves the prompt empty" "${prompt% }"
    line "and is shown" "manny: Which folder do you mean?"

    fresh "pipes"
    keys "manny piped | cat" Enter
    last_line "a pipe leaves the prompt empty" "${prompt% }"
    line "and gets the plain command" "echo asked: piped"

    # Rewriting the line from a key binding came with bash 4.
    if "$shell" -c '((BASH_VERSINFO[0] >= 4))'; then
        fresh "Ctrl+G"
        keys "count the files"
        keys C-g
        last_line "Ctrl+G turns the line into the command" "$(filled 'echo asked: count the files')"
        line "and it has not run" "asked: count the files" no
    fi

    fresh "own shell"
    keys "manny cdtmp" Enter
    last_line "a new prompt after a cd and an alias" "${prompt% }"
    keys Up Enter
    last_line "a new prompt after running them" "${prompt% }"
    line "your own shell runs it, alias and all" "alias ran in /tmp"

    # A prompt that takes a while to draw (starship, say) used to show a
    # stray ^[[0n line when the command was put on the prompt.
    fresh "slow prompt"
    keys "PROMPT_COMMAND='sleep 0.3; echo'" Enter
    keys "manny show disk usage" Enter
    sleep 1
    last_line "a slow prompt still gets a new prompt" "${prompt% }"
    line "the command is printed" "echo asked: show disk usage"
    line "and nothing stray is shown" '^[[0n' no
    keys "unset PROMPT_COMMAND" Enter

    fresh "update"
    keys "manny update" Enter
    last_line "a new prompt follows" "${prompt% }"
    line "the update command is printed" "$update_command"
    line "with the hint" "Press Up to edit or run it."
    keys Up
    last_line "Up brings the update command to the prompt" "$(filled "$update_command")"

    local init='eval "$(manny --shell-init bash)"' load_rc='[ -r ~/.bashrc ] && . ~/.bashrc'
    local add_lines="printf '%s\\n' '$init' >> ~/.bashrc && printf '%s\\n' '$load_rc' >> ~/.bash_profile"
    local save_key="(mkdir -p ~/.config/manny && cd ~/.config/manny && touch config && chmod 600 config && \
read -rsp 'Anthropic API key: ' key && echo && printf 'api_key = %s\\n' \"\$key\" >> config)"

    fresh "setup"
    keys "manny setup" Enter
    last_line "a new prompt follows" "${prompt% }"
    line "setup says what it found" "  to do  ~/.bashrc does not load manny yet"
    line "the key in the environment counts" "  ok     API key found in the environment variable MANNY_API_KEY"
    line "the command for the startup lines is printed" "$add_lines"
    check "nothing has changed yet" lacks_line "$work/home/.bashrc" "$init"
    keys Up
    last_line "Up brings it to the prompt" "$(filled "$add_lines")"
    keys Enter
    last_line "Enter leaves a new prompt" "${prompt% }"
    check "Enter adds the line to ~/.bashrc" has_line "$work/home/.bashrc" "$init"
    check "and has the login file load ~/.bashrc" has_line "$work/home/.bash_profile" "$load_rc"
    keys "manny setup" Enter
    last_line "a new prompt after setup again" "${prompt% }"
    line "which says everything is set up" "Everything is set up."

    fresh "saving a key"
    keys "unset MANNY_API_KEY" Enter
    keys "manny setup" Enter
    last_line "a new prompt follows" "${prompt% }"
    line "without a key, setup prints the command that asks for one" "$save_key"
    keys Up Enter
    last_line "Up and Enter ask for the key" "Anthropic API key:"
    keys "sk-ant-made-up" Enter
    last_line "a new prompt after the key" "${prompt% }"
    nowhere "the key is not shown" "sk-ant-made-up"
    check "the key is saved" has_line "$work/home/.config/manny/config" "api_key = sk-ant-made-up"
    check "in a file only you can read" only_mine "$work/home/.config/manny/config"
    keys "manny setup" Enter
    last_line "a new prompt after setup again" "${prompt% }"
    line "which finds the saved key" "  ok     API key found in ~/.config/manny/config"

    # A ~/.bash_profile made for one PATH line hides the ~/.profile that
    # loads ~/.bashrc. Setup has it load ~/.profile, not ~/.bashrc alone.
    local load_profile='[ -r ~/.profile ] && . ~/.profile'
    printf '%s\n' 'export PATH="$HOME/.cargo/bin:$PATH"' > "$work/home/.bash_profile"
    printf '%s\n' "$load_rc" > "$work/home/.profile"
    fresh "a hidden ~/.profile"
    keys "manny setup" Enter
    last_line "a new prompt follows" "${prompt% }"
    line "setup sees that ~/.profile is not read" "  to do  ~/.bash_profile is read instead of ~/.profile, which is what loads ~/.bashrc, so login shells miss both (ssh, and every new terminal window on macOS)"
    line "and prints the command that loads it" "printf '%s\\n' '$load_profile' >> ~/.bash_profile"
    keys Up Enter
    last_line "Up and Enter leave a new prompt" "${prompt% }"
    check "the line is in ~/.bash_profile" has_line "$work/home/.bash_profile" "$load_profile"
    keys "manny setup" Enter
    last_line "a new prompt after setup again" "${prompt% }"
    line "which follows the chain to ~/.bashrc" "  ok     ~/.bash_profile loads ~/.profile, which loads ~/.bashrc"
    line "and says everything is set up" "Everything is set up."
}

# What `manny update` gives depends on where this binary was built.
update_command=$(HOME="$work/home" "$work/bin/manny" update)

shells=("$@")
[[ ${#shells[@]} -gt 0 ]] || shells=(bash zsh fish)
tested=0
for shell in "${shells[@]}"; do
    shell_name=$(basename "$shell")
    case $shell_name in
        bash | zsh | fish) ;;
        *) echo "$shell: not a shell this test knows" >&2; exit 2 ;;
    esac
    if ! command -v "$shell" >/dev/null; then
        echo "$shell: not installed, skipped"
        continue
    fi
    tested=$((tested + 1))
    start_shell "$shell"
    if [[ $shell_name == bash ]]; then
        echo "$shell $("$shell" -c 'echo $BASH_VERSION')"
        run_bash_checks
    else
        echo "$shell"
        run_checks
    fi
done

[[ $tested -gt 0 ]] || { echo "none of the shells asked for are installed" >&2; exit 2; }
if [[ $failures -gt 0 ]]; then
    echo "$failures check(s) failed"
    exit 1
fi
echo "all checks passed"
