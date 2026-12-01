//! Choosing one of several commands with a single keypress.
//!
//! The list is drawn on the terminal itself, not on stdout, so stdout stays
//! free for the command that was chosen.

use std::env;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, RawFd};

#[derive(Debug, PartialEq)]
pub enum Choice {
    /// Index into the list that was offered.
    Picked(usize),
    Cancelled,
    /// There is no terminal to ask on.
    NoTerminal,
}

/// What one byte from the keyboard means while the list is showing.
#[derive(Debug, PartialEq)]
enum Key {
    Pick(usize),
    Cancel,
    /// Esc alone cancels, but it also starts the sequence an arrow or
    /// function key sends, so the caller has to look at what follows.
    Escape,
    Ignore,
}

fn key(byte: u8, count: usize) -> Key {
    match byte {
        b'\r' | b'\n' => Key::Pick(0),
        b'1'..=b'9' if usize::from(byte - b'0') <= count => Key::Pick(usize::from(byte - b'1')),
        b'q' | b'Q' | 0x03 | 0x04 => Key::Cancel,
        0x1b => Key::Escape,
        _ => Key::Ignore,
    }
}

fn styled() -> bool {
    env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && env::var("TERM").is_ok_and(|term| !term.is_empty() && term != "dumb")
}

fn menu(commands: &[String], styled: bool) -> String {
    let (bold, dim, reset) = if styled { ("\x1b[1m", "\x1b[2m", "\x1b[0m") } else { ("", "", "") };
    let mut text = String::new();
    for (index, command) in commands.iter().enumerate() {
        // The reply is shown as text. A control character in it must not
        // reach the terminal, where it could move the cursor or hide a line.
        let shown: String = command.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
        text.push_str(&format!("  {bold}{}{reset}  {shown}\n", index + 1));
    }
    text.push_str(&format!("{dim}Press 1-{} to choose, Enter for 1, q to cancel{reset}", commands.len()));
    text
}

/// Keeps the terminal in single-keypress mode until dropped.
struct KeypressMode {
    fd: RawFd,
    saved: libc::termios,
}

impl KeypressMode {
    fn enter(tty: &File) -> Option<KeypressMode> {
        let fd = tty.as_raw_fd();
        let mut saved = MaybeUninit::<libc::termios>::uninit();
        // SAFETY: `fd` is an open terminal and `saved` is a valid place for
        // tcgetattr to write, which it has done whenever it returns 0.
        let saved = unsafe {
            if libc::tcgetattr(fd, saved.as_mut_ptr()) != 0 {
                return None;
            }
            saved.assume_init()
        };
        let mut mode = saved;
        // No waiting for Enter, no echo, and Ctrl+C arrives as a key so the
        // terminal is always put back before manny exits.
        mode.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
        mode.c_cc[libc::VMIN] = 1;
        mode.c_cc[libc::VTIME] = 0;
        // SAFETY: `mode` is a complete termios copied from the one above.
        // TCSAFLUSH also drops keys typed before the list was on screen.
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &mode) } != 0 {
            return None;
        }
        Some(KeypressMode { fd, saved })
    }

    /// Whether a byte arrives within the given number of milliseconds. The
    /// byte stays in the queue.
    fn input_within(&self, ms: i32) -> bool {
        let mut poll = libc::pollfd { fd: self.fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd is passed, with a count of one.
        unsafe { libc::poll(&mut poll, 1, ms) > 0 }
    }

    /// Whether another byte arrives within a moment, as it does for the rest
    /// of an arrow key's sequence but not after Esc pressed alone.
    fn more_follows(&self) -> bool {
        self.input_within(50)
    }

    /// Puts the terminal back with the queued input kept and never shown.
    /// macOS runs queued input through the line discipline again when
    /// line-at-a-time mode returns, and echoes it then if echo is on. So
    /// that mode returns first with echo still off, a poll makes macOS do
    /// its re-run now, and echo comes back last, on its own, which queues
    /// nothing again. On Linux the steps are harmless.
    fn leave_keeping_input(self) {
        let mut quiet = self.saved;
        quiet.c_lflag &= !libc::ECHO;
        // SAFETY: `quiet` is a complete termios copied from the saved one.
        unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &quiet) };
        self.input_within(0);
        // Dropping `self` restores the saved settings, echo included.
    }
}

impl Drop for KeypressMode {
    fn drop(&mut self) {
        // SAFETY: restores the settings read from this same terminal.
        unsafe { libc::tcsetattr(self.fd, libc::TCSANOW, &self.saved) };
    }
}

fn open_terminal() -> Option<File> {
    OpenOptions::new().read(true).write(true).open("/dev/tty").ok()
}

/// Throws away keys typed while the answer was on its way. The command is
/// about to land on a prompt where Enter runs it, and an Enter pressed before
/// the command could be read must not be the one that does.
pub fn discard_typeahead() {
    if let Some(tty) = open_terminal() {
        // SAFETY: the descriptor is an open terminal for the whole call.
        unsafe { libc::tcflush(tty.as_raw_fd(), libc::TCIFLUSH) };
    }
}

/// Asks the terminal for a status report and leaves its answer, `ESC [ 0 n`,
/// queued as input for the shell: the bash setup binds that sequence to
/// putting the command on the prompt. The answer is waited for with echo
/// off, so it is not shown as `^[[0n` when the shell takes a while to start
/// reading, as it does with a slow prompt. Returns false when no answer came
/// within a second.
pub fn cue_prompt() -> bool {
    let Some(mut tty) = open_terminal() else { return false };
    // Entering keypress mode also drops anything typed before now, so the
    // next byte in is the answer.
    let Some(mode) = KeypressMode::enter(&tty) else { return false };
    let answered = tty.write_all(b"\x1b[5n").is_ok() && mode.input_within(1000);
    mode.leave_keeping_input();
    answered
}

/// Shows the commands as a numbered list and waits for one keypress.
pub fn choose(commands: &[String]) -> Choice {
    let Some(mut tty) = open_terminal() else { return Choice::NoTerminal };
    let Some(mode) = KeypressMode::enter(&tty) else { return Choice::NoTerminal };
    let styled = styled();
    if tty.write_all(menu(commands, styled).as_bytes()).is_err() {
        return Choice::NoTerminal;
    }

    let mut byte = [0u8; 1];
    let choice = loop {
        if !matches!(tty.read(&mut byte), Ok(1)) {
            break Choice::Cancelled;
        }
        match key(byte[0], commands.len()) {
            Key::Pick(index) => break Choice::Picked(index),
            Key::Cancel => break Choice::Cancelled,
            Key::Escape if !mode.more_follows() => break Choice::Cancelled,
            Key::Escape => {
                while mode.more_follows() && matches!(tty.read(&mut byte), Ok(1)) {}
            }
            Key::Ignore => {}
        }
    };
    // Clear the hint so the prompt that follows starts on a clean line.
    let _ = tty.write_all(if styled { b"\r\x1b[2K" } else { b"\n" });
    choice
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_keys_pick_only_what_is_on_the_list() {
        assert_eq!(key(b'1', 3), Key::Pick(0));
        assert_eq!(key(b'3', 3), Key::Pick(2));
        assert_eq!(key(b'4', 3), Key::Ignore);
        assert_eq!(key(b'0', 3), Key::Ignore);
        assert_eq!(key(b'x', 3), Key::Ignore);
    }

    #[test]
    fn enter_takes_the_first_and_q_or_ctrl_c_cancels() {
        assert_eq!(key(b'\r', 3), Key::Pick(0));
        assert_eq!(key(b'\n', 3), Key::Pick(0));
        for byte in [b'q', b'Q', 0x03, 0x04] {
            assert_eq!(key(byte, 3), Key::Cancel);
        }
        assert_eq!(key(0x1b, 3), Key::Escape);
    }

    #[test]
    fn menu_numbers_each_command_and_ends_with_the_hint() {
        let commands = vec!["ls -la".to_string(), "du -sh *".to_string()];
        assert_eq!(
            menu(&commands, false),
            "  1  ls -la\n  2  du -sh *\nPress 1-2 to choose, Enter for 1, q to cancel"
        );
        assert!(menu(&commands, true).contains("\x1b[1m2\x1b[0m  du -sh *"));
    }

    #[test]
    fn menu_shows_control_characters_as_question_marks() {
        let commands = vec!["echo hi\x1b[2J".to_string(), "ls".to_string()];
        assert!(menu(&commands, false).starts_with("  1  echo hi?[2J\n"));
    }
}
