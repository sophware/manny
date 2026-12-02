# manny shell integration for fish. Add this line to
# ~/.config/fish/config.fish:
#
#     manny --shell-init fish | source
#
#   manny <request>   leaves the suggested command on your prompt
#   Ctrl+G            turns the words on your prompt into a command
#
# Either way the command is only typed in for you. Nothing runs until you
# press Enter.
#
# The Ctrl+G binding is adapted from lxask's (https://github.com/arxhr007/lxask,
# MIT License, Copyright (c) 2026 Aaron Thomas). See NOTICE in the manny repository.

function manny --description 'Ask manny and leave the command on the prompt'
    # Pipes, scripts and (manny ...) get the plain command, as they always did.
    if not isatty stdin; or not isatty stdout
        command manny $argv
        return
    end
    set -l suggestion (command manny --pick $argv | string collect)
    set -l failed $pipestatus[1]
    test $failed -eq 0; or return $failed
    test -n "$suggestion"; and commandline -r -- $suggestion
    return 0
end

# Ctrl+G: ask about the words on the prompt and replace them with the answer.
function __manny_ask_line
    set -l line (commandline | string collect)
    string match -qr '\S' -- $line; or return 0
    # Whatever manny prints (a question back, an error, the list of choices)
    # goes below the request, and the prompt is then drawn again under that.
    echo
    set -l suggestion (command manny --pick -- $line | string collect)
    if test $pipestatus[1] -eq 0; and test -n "$suggestion"
        commandline -r -- $suggestion
    end
    commandline -f repaint
end

bind \cg __manny_ask_line
bind -M insert \cg __manny_ask_line
