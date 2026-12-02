# manny shell integration for bash. Add this line to ~/.bashrc:
#
#     eval "$(manny --shell-init bash)"
#
#   manny <request>   prints the suggested command and adds it to your
#                     history, so Up brings it to the prompt to edit or run
#   Ctrl+G            turns the words on your prompt into a command
#
# Nothing runs until you press Enter on it.
#
# The Ctrl+G binding is adapted from lxask's (https://github.com/arxhr007/lxask,
# MIT License, Copyright (c) 2026 Aaron Thomas). See NOTICE in the manny repository.

# Ctrl+G: ask about the words on the prompt and replace them with the answer.
__manny_ask_line() {
    [[ $READLINE_LINE == *[![:space:]]* ]] || return 0
    local suggestion
    suggestion=$(command manny --pick -- "$READLINE_LINE") || return
    [[ -n $suggestion ]] || return 0
    READLINE_LINE=$suggestion
    # Counted in bytes, which puts the cursor at the end in every bash version.
    local LC_ALL=C
    READLINE_POINT=${#READLINE_LINE}
}

manny() {
    # Pipes, scripts and $(manny ...) get the plain command, as they always did.
    if [[ ! -t 0 || ! -t 1 ]]; then
        command manny "$@"
        return
    fi
    local suggestion
    suggestion=$(command manny --pick "$@") || return
    [[ -n $suggestion ]] || return 0
    printf '%s\n' "$suggestion"
    history -s -- "$suggestion"
    printf 'Press Up to edit or run it.\n' >&2
}

# Rewriting the line from a key binding came with bash 4.
if [[ $- == *i* ]] && ((BASH_VERSINFO[0] >= 4)); then
    bind -m emacs -x '"\C-g": __manny_ask_line'
    bind -m vi-insert -x '"\C-g": __manny_ask_line'
fi
