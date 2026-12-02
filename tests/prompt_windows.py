#!/usr/bin/env python3
"""Checks the shell setup in real cmd and PowerShell sessions on Windows.

The Windows counterpart of tests/prompt.sh: that a suggested command reaches
the prompt (typed onto it in cmd, one Up away in PowerShell), that it does not
run until Enter is pressed, and that pipes still get plain output. It also
checks that manny tells Claude which shell it was started from.

Each shell runs in a pseudo console, as it does inside Windows Terminal, and
talks to tests/mock_api.py instead of the real API. Needs the pywinpty and
pyte packages:

    cargo build --release
    python -m pip install pywinpty pyte
    python tests/prompt_windows.py [shell...]

A shell is cmd, powershell (Windows PowerShell 5.1) or pwsh (PowerShell 7).
All three are tested when none is named. MANNY_BIN points the test at a
different manny.exe.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time

import pyte
from winpty import PtyProcess

HERE = os.path.dirname(os.path.abspath(__file__))
PROMPT = "READY>"
MENU_HINT = "Press 1-3 to choose, Enter for 1, q to cancel"
ENTER, ESCAPE, UP, CTRL_G = "\r", "\x1b", "\x1b[A", "\x07"

failures = 0


class Session:
    """A shell in a pseudo console, and the screen it has drawn so far."""

    def __init__(self, command, env, cwd):
        # Wide enough for the update command to stay on one line.
        self.screen = pyte.Screen(250, 30)
        self.stream = pyte.Stream(self.screen)
        self.lock = threading.Lock()
        self.process = PtyProcess.spawn(command, env=env, cwd=cwd, dimensions=(30, 250))
        # The console asks the terminal where the cursor is and what it can
        # do, and waits for the answers before it shows anything.
        self.screen.write_process_input = self.process.write
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        while True:
            try:
                text = self.process.read(4096)
            except (EOFError, OSError):
                return
            with self.lock:
                self.stream.feed(text)

    def keys(self, *keys):
        for key in keys:
            self.process.write(key)
            # A lone Esc is only a keypress once nothing follows it.
            time.sleep(0.3 if key == ESCAPE else 0.05)

    def lines(self):
        """The screen without trailing blank lines."""
        with self.lock:
            rows = [row.rstrip() for row in self.screen.display]
        while rows and not rows[-1]:
            rows.pop()
        return rows

    def close(self):
        self.process.terminate(force=True)


def report(ok, what, detail, session):
    global failures
    if ok:
        print("  ok    " + what)
        return
    failures += 1
    print("  FAIL  " + what)
    print("        " + detail)
    for row in session.lines():
        print("        | " + row)


def last_line(session, what, want, seconds=20, quiet=False):
    """Waits until the last line of the screen is exactly `want`."""
    deadline = time.time() + seconds
    while time.time() < deadline:
        rows = session.lines()
        if rows and rows[-1] == want:
            if not quiet:
                report(True, what, "", session)
            return True
        time.sleep(0.1)
    report(False, what, "wanted the last line to be: " + want, session)
    return False


def line(session, what, want, expect=True):
    """Checks that a whole line equal to `want` is on the screen, or is not."""
    found = want in session.lines()
    report(found == expect, what, 'line "%s" on screen: %s, wanted: %s' % (want, found, expect), session)


def fresh(session, what):
    session.keys(ESCAPE, "cls", ENTER)
    last_line(session, "a clean prompt before: " + what, PROMPT, quiet=True)


def start(command, setup, env, cwd):
    session = Session(command, env, cwd)
    deadline = time.time() + 60
    while time.time() < deadline and not any(row.endswith(">") for row in session.lines()):
        time.sleep(0.2)
    for step in setup:
        session.keys(step, ENTER)
        time.sleep(1)
    fresh(session, "the first check")
    return session


def filled(command):
    """What the prompt looks like with a command waiting on it."""
    return PROMPT + " " + command


def check_cmd(session, update):
    """cmd types the command onto the prompt."""
    fresh(session, "one command")
    session.keys("manny show disk usage", ENTER)
    last_line(session, "one command lands on the prompt", filled("echo asked: show disk usage"))
    line(session, "and has not run", "asked: show disk usage", False)
    session.keys(ENTER)
    last_line(session, "Enter leaves a new prompt", PROMPT)
    line(session, "Enter runs it", "asked: show disk usage")

    fresh(session, "which shell")
    session.keys("manny whichshell", ENTER)
    last_line(session, "Claude is told the shell is cmd", filled("echo shell=cmd.exe, the Windows Command Prompt"))

    fresh(session, "choosing")
    session.keys("manny -3 list things", ENTER)
    last_line(session, "three commands are listed", MENU_HINT)
    session.keys("2")
    last_line(session, "pressing 2 puts the second on the prompt", filled("echo second choice"))
    line(session, "and it has not run", "second choice", False)

    fresh(session, "cancelling")
    session.keys("manny -3 list things", ENTER)
    last_line(session, "three commands are listed again", MENU_HINT)
    session.keys("q")
    last_line(session, "q leaves an empty prompt", PROMPT)
    session.keys("echo status=%errorlevel%", ENTER)
    last_line(session, "a new prompt after the status", PROMPT)
    line(session, "q exits with 130", "status=130")

    fresh(session, "typing ahead")
    session.keys("manny slow thing", ENTER, ENTER, ENTER)
    time.sleep(2)
    last_line(session, "Enter pressed early is thrown away", filled("echo asked: slow thing"))
    line(session, "so nothing ran", "asked: slow thing", False)

    fresh(session, "a question back")
    session.keys("manny vague", ENTER)
    last_line(session, "a question back leaves the prompt empty", PROMPT)
    line(session, "and is shown", "manny: Which folder do you mean?")

    fresh(session, "pipes")
    session.keys("manny piped | findstr asked", ENTER)
    last_line(session, "a pipe leaves the prompt empty", PROMPT)
    line(session, "and gets the plain command", "echo asked: piped")

    fresh(session, "letters outside ASCII")
    session.keys("manny accent caf\u00e9", ENTER)
    last_line(session, "letters outside ASCII arrive whole", filled("echo asked: accent caf\u00e9"))

    fresh(session, "update")
    session.keys("manny update", ENTER)
    last_line(session, "the update command lands on the prompt", filled(update))

    fresh(session, "batch files")
    session.keys("echo @manny from a batch file> batch.cmd", ENTER)
    session.keys("batch.cmd", ENTER)
    last_line(session, "a batch file leaves the prompt empty", PROMPT)
    line(session, "and gets the plain command", "echo asked: from a batch file")


def check_powershell(session, label, update):
    """PowerShell prints the command and adds it to history, one Up away."""
    fresh(session, "one command")
    session.keys("manny show disk usage", ENTER)
    last_line(session, "a new prompt follows", PROMPT)
    line(session, "the command is printed", "Write-Host 'asked: show disk usage'")
    line(session, "with the hint", "Press Up to edit or run it.")
    line(session, "and has not run", "asked: show disk usage", False)
    session.keys(UP)
    last_line(session, "Up brings it to the prompt", filled("Write-Host 'asked: show disk usage'"))
    session.keys(ENTER)
    last_line(session, "Enter leaves a new prompt", PROMPT)
    line(session, "Enter runs it", "asked: show disk usage")

    fresh(session, "which shell")
    session.keys("manny whichshell", ENTER)
    last_line(session, "a new prompt follows", PROMPT)
    line(session, "Claude is told the shell is " + label, "Write-Host 'shell=%s'" % label)

    fresh(session, "choosing")
    session.keys("manny -3 list things", ENTER)
    last_line(session, "three commands are listed", MENU_HINT)
    session.keys("2")
    last_line(session, "pressing 2 gives a new prompt", PROMPT)
    line(session, "the second is printed", "Write-Host 'second choice'")
    line(session, "and has not run", "second choice", False)
    session.keys(UP)
    last_line(session, "Up brings the second to the prompt", filled("Write-Host 'second choice'"))

    fresh(session, "cancelling")
    session.keys("manny -3 list things", ENTER)
    last_line(session, "three commands are listed again", MENU_HINT)
    session.keys("q")
    last_line(session, "q leaves an empty prompt", PROMPT)
    session.keys("echo status=$LASTEXITCODE", ENTER)
    last_line(session, "a new prompt after the status", PROMPT)
    line(session, "q exits with 130", "status=130")

    fresh(session, "typing ahead")
    session.keys("manny slow thing", ENTER, ENTER, ENTER)
    time.sleep(2)
    last_line(session, "Enter pressed early leaves an empty prompt", PROMPT)
    line(session, "the command is printed", "Write-Host 'asked: slow thing'")
    line(session, "and nothing ran", "asked: slow thing", False)

    fresh(session, "a question back")
    session.keys("manny vague", ENTER)
    last_line(session, "a question back leaves the prompt empty", PROMPT)
    line(session, "and is shown", "manny: Which folder do you mean?")

    fresh(session, "pipes")
    session.keys('manny piped | ForEach-Object { "got: $_" }', ENTER)
    last_line(session, "a pipe leaves the prompt empty", PROMPT)
    line(session, "and gets the plain command", "got: Write-Host 'asked: piped'")
    line(session, "without the hint", "Press Up to edit or run it.", False)

    fresh(session, "a variable")
    session.keys('$command = manny kept; "got: $command"', ENTER)
    last_line(session, "a new prompt after the assignment", PROMPT)
    line(session, "a variable gets the command", "got: Write-Host 'asked: kept'")

    # PowerShell reads a program's output in the console's code page unless
    # the setup says otherwise, which turns such letters into two wrong ones.
    fresh(session, "letters outside ASCII")
    session.keys("manny accent caf\u00e9", ENTER)
    last_line(session, "a new prompt follows", PROMPT)
    line(session, "letters outside ASCII arrive whole", "Write-Host 'asked: accent caf\u00e9'")
    session.keys(UP)
    last_line(session, "and reach the history whole", filled("Write-Host 'asked: accent caf\u00e9'"))

    fresh(session, "update")
    session.keys("manny update", ENTER)
    last_line(session, "a new prompt follows", PROMPT)
    line(session, "the update command is printed", update)
    session.keys(UP)
    last_line(session, "Up brings the update command to the prompt", filled(update))

    fresh(session, "Ctrl+G")
    session.keys("count the files")
    session.keys(CTRL_G)
    last_line(session, "Ctrl+G turns the line into the command", filled("Write-Host 'asked: count the files'"))
    line(session, "and it has not run", "asked: count the files", False)


# The command that starts each shell with no startup files of its own, and
# for PowerShell how manny names that version to Claude.
SHELLS = {
    "cmd": (["cmd.exe", "/d"], None),
    "powershell": (["powershell.exe", "-NoLogo", "-NoProfile"], "Windows PowerShell 5.1"),
    "pwsh": (["pwsh.exe", "-NoLogo", "-NoProfile"], "PowerShell 7"),
}
CMD_SETUP = ["prompt READY$G$S", "manny --shell-init cmd > init.cmd", "init.cmd"]
POWERSHELL_SETUP = [
    "function prompt { 'READY> ' }",
    # Nothing from an earlier session in the history, and no greyed-out
    # guesses after the cursor. Windows PowerShell has no such guesses to
    # turn off.
    "Set-PSReadLineOption -HistorySaveStyle SaveNothing",
    "try { Set-PSReadLineOption -PredictionSource None } catch {}",
    "manny --shell-init powershell | Out-String | Invoke-Expression",
]


def main():
    # The screen is printed when a check fails, whatever is on it.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    manny = os.environ.get("MANNY_BIN", os.path.join(HERE, "..", "target", "release", "manny.exe"))
    if not os.path.isfile(manny):
        sys.exit("no manny binary at %s. Run: cargo build --release" % manny)
    names = sys.argv[1:] or list(SHELLS)
    for name in names:
        if name not in SHELLS:
            sys.exit("%s: not a shell this test knows" % name)

    work = tempfile.mkdtemp(prefix="manny-test-")
    for folder in ("bin", "cwd"):
        os.mkdir(os.path.join(work, folder))
    shutil.copy(manny, os.path.join(work, "bin", "manny.exe"))
    port_file = os.path.join(work, "port")
    mock = subprocess.Popen([sys.executable, os.path.join(HERE, "mock_api.py"), port_file])
    try:
        deadline = time.time() + 10
        while time.time() < deadline and not (os.path.isfile(port_file) and os.path.getsize(port_file)):
            time.sleep(0.1)
        with open(port_file) as file:
            port = file.read().strip()

        env = dict(os.environ)
        env["PATH"] = os.path.join(work, "bin") + os.pathsep + env["PATH"]
        env["MANNY_API_KEY"] = "test"
        env["MANNY_BASE_URL"] = "http://127.0.0.1:" + port
        # The shell is to be found, not given.
        env.pop("MANNY_SHELL", None)

        tested = 0
        for name in names:
            command, label = SHELLS[name]
            if not shutil.which(command[0]):
                print("%s: not installed, skipped" % name)
                continue
            tested += 1
            print(name)
            # What `manny update` gives depends on where this binary was built
            # and on the shell that will run it.
            update = subprocess.run(
                [os.path.join(work, "bin", "manny.exe"), "update"],
                env=dict(env, MANNY_SHELL=name),
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            session = start(command, POWERSHELL_SETUP if label else CMD_SETUP, env, os.path.join(work, "cwd"))
            if label:
                check_powershell(session, label, update)
            else:
                check_cmd(session, update)
            session.close()
    finally:
        mock.kill()
        shutil.rmtree(work, ignore_errors=True)

    if not tested:
        sys.exit("none of the shells asked for are installed")
    if failures:
        sys.exit("%d check(s) failed" % failures)
    print("all checks passed")


if __name__ == "__main__":
    main()
