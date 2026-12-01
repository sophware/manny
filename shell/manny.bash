# manny shell integration for bash. Add this line to ~/.bashrc:
#
#     eval "$(manny --shell-init bash)"
#
#   manny <request>   leaves the suggested command on your prompt
#   Ctrl+G            turns the words on your prompt into a command
#
# Either way the command is only typed in for you. Nothing runs until you
# press Enter.

__manny_pending=

# Puts the waiting command on the prompt. Readline calls this when it reads
# the terminal's answer to the status query that manny() has sent, which is
# the one way a bash function can reach the prompt that comes after it.
__manny_fill() {
    [[ -n $__manny_pending ]] || return 0
    READLINE_LINE=$__manny_pending
    __manny_pending=
    # Counted in bytes, which puts the cursor at the end in every bash version.
    local LC_ALL=C
    READLINE_POINT=${#READLINE_LINE}
}

# Ctrl+G: ask about the words on the prompt and replace them with the answer.
__manny_ask_line() {
    [[ $READLINE_LINE == *[![:space:]]* ]] || return 0
    local suggestion
    suggestion=$(command manny --pick -- "$READLINE_LINE") || return
    [[ -n $suggestion ]] || return 0
    READLINE_LINE=$suggestion
    local LC_ALL=C
    READLINE_POINT=${#READLINE_LINE}
}

manny() {
    # Pipes, scripts and $(manny ...) get the plain command, as they always did.
    if [[ ! -t 0 || ! -t 1 ]]; then
        command manny "$@"
        return
    fi
    # On bash 5 the command reaches the prompt through a cue: manny asks the
    # terminal for a status report and leaves the answer queued as input,
    # and __manny_fill, bound to that answer, puts the command on the line.
    local cue=()
    if ((BASH_VERSINFO[0] >= 5)) && [[ ${TERM:-dumb} != dumb ]]; then
        cue=(--cue)
    fi
    local suggestion status
    suggestion=$(command manny --pick "${cue[@]}" "$@")
    status=$?
    [[ -n $suggestion ]] || return $status
    if ((status == 0)) && ((${#cue[@]})); then
        __manny_pending=$suggestion
        return 0
    fi
    # The prompt cannot be reached (an older bash, a terminal that gave no
    # cue), so the command goes into history instead.
    if ((status == 0 || status == 6)); then
        printf '%s\n' "$suggestion"
        history -s -- "$suggestion"
        printf 'Press Up to edit or run it.\n' >&2
        return 0
    fi
    return $status
}

if [[ $- == *i* ]] && ((BASH_VERSINFO[0] >= 5)); then
    bind -m emacs -x '"\e[0n": __manny_fill'
    bind -m vi-insert -x '"\e[0n": __manny_fill'
    bind -m vi-command -x '"\e[0n": __manny_fill'
fi
# Rewriting the line from a key binding came with bash 4.
if [[ $- == *i* ]] && ((BASH_VERSINFO[0] >= 4)); then
    bind -m emacs -x '"\C-g": __manny_ask_line'
    bind -m vi-insert -x '"\C-g": __manny_ask_line'
fi
