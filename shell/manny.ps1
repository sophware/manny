# manny shell integration for PowerShell: Windows PowerShell 5.1 and
# PowerShell 7. Add this line to your profile (`notepad $PROFILE` opens it):
#
#     manny --shell-init powershell | Out-String | Invoke-Expression
#
#   manny <request>   prints the suggested command and adds it to your
#                     history, so Up brings it to the prompt to edit or run
#   Ctrl+G            turns the words on your prompt into a command
#
# Nothing runs until you press Enter on it.

# Runs the manny program, which the function of the same name hides, and
# gives back what it printed as one string.
function global:__manny_program {
    param([string[]] $Words)
    $program = Get-Command -Name manny -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if (-not $program) {
        Write-Host 'manny: the manny program is not on your PATH'
        $global:LASTEXITCODE = 127
        return
    }
    # PowerShell reads a program's output in the console's code page, and
    # manny writes UTF-8, so the console is switched over for the call.
    $encoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
        $lines = & $program.Path @Words
    } finally {
        [Console]::OutputEncoding = $encoding
    }
    if ($null -ne $lines) { $lines -join "`n" }
}

function global:manny {
    # A pipe gets the plain command, as it always did.
    if ($MyInvocation.PipelinePosition -lt $MyInvocation.PipelineLength -or
        [Console]::IsInputRedirected -or [Console]::IsOutputRedirected) {
        __manny_program $args
        return
    }
    $suggestion = __manny_program (@('--pick') + $args)
    if ($LASTEXITCODE -ne 0 -or -not $suggestion) { return }
    # Written as output, so `$command = manny ...` still gets the command.
    $suggestion
    if ('Microsoft.PowerShell.PSConsoleReadLine' -as [type]) {
        [Microsoft.PowerShell.PSConsoleReadLine]::AddToHistory($suggestion)
        Write-Host 'Press Up to edit or run it.'
    }
}

# Ctrl+G: ask about the words on the prompt and replace them with the answer.
if (Get-Command -Name Set-PSReadLineKeyHandler -ErrorAction SilentlyContinue) {
    Set-PSReadLineKeyHandler -Chord 'Ctrl+g' -BriefDescription 'MannyAsk' `
        -Description 'Turn the words on the prompt into a command' -ScriptBlock {
        $line = $null
        $cursor = $null
        [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref] $line, [ref] $cursor)
        if ($line -notmatch '\S') { return }
        # Whatever manny prints (a question back, an error, the list of
        # choices) goes below the request, and the prompt is then drawn again
        # under that.
        [Microsoft.PowerShell.PSConsoleReadLine]::SetCursorPosition($line.Length)
        [Console]::WriteLine()
        $suggestion = __manny_program @('--pick', '--', $line)
        [Microsoft.PowerShell.PSConsoleReadLine]::InvokePrompt($null, [Console]::CursorTop)
        if ($LASTEXITCODE -eq 0 -and $suggestion) {
            [Microsoft.PowerShell.PSConsoleReadLine]::Replace(0, $line.Length, $suggestion)
        }
    }
}
