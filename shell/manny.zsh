# manny shell integration for zsh. Add this line to ~/.zshrc:
#
#     eval "$(manny --shell-init zsh)"
#
#   manny <request>   leaves the suggested command on your prompt
#   Ctrl+G            turns the words on your prompt into a command
#
# Either way the command is only typed in for you. Nothing runs until you
# press Enter.
#
# The Ctrl+G binding is adapted from lxask's (https://github.com/arxhr007/lxask,
# MIT License, Copyright (c) 2026 Aaron Thomas). See NOTICE in the manny repository.

# zsh would otherwise expand ? and * in a request before manny sees them, and
# stop with "no matches found" on `manny what is my ip?`.
alias manny='noglob manny'

# The `function` keyword keeps the alias above out of the definition.
function manny {
    # Pipes, scripts and $(manny ...) get the plain command, as they always did.
    if [[ ! -t 0 || ! -t 1 ]]; then
        command manny "$@"
        return
    fi
    local suggestion
    suggestion=$(command manny --pick "$@") || return
    [[ -n $suggestion ]] && print -rz -- "$suggestion"
    return 0
}

# Ctrl+G: ask about the words on the prompt and replace them with the answer.
function __manny_ask_line {
    [[ -n ${BUFFER//[[:space:]]/} ]] || return 0
    local suggestion
    # Whatever manny prints (a question back, an error, the list of choices)
    # goes above the prompt, which is then drawn again.
    zle -I
    suggestion=$(command manny --pick -- "$BUFFER") || return
    [[ -n $suggestion ]] || return 0
    BUFFER=$suggestion
    CURSOR=${#BUFFER}
}

zle -N __manny_ask_line
bindkey -M emacs '^G' __manny_ask_line
bindkey -M viins '^G' __manny_ask_line
