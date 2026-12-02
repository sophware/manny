//! The terminal on Linux and macOS: `/dev/tty` and termios.

use std::env;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;

/// The terminal manny was started in, whatever stdin and stdout are
/// connected to. Dropping it puts back any setting that was changed.
pub struct Terminal {
    tty: File,
    saved: Option<libc::termios>,
}

impl Terminal {
    pub fn open() -> Option<Terminal> {
        let tty = OpenOptions::new().read(true).write(true).open("/dev/tty").ok()?;
        Some(Terminal { tty, saved: None })
    }

    /// Whether bold, dim and line-clearing sequences can be written to it.
    pub fn supports_styles(&mut self) -> bool {
        env::var("TERM").is_ok_and(|term| !term.is_empty() && term != "dumb")
    }

    /// Switches to single-keypress mode and drops keys typed before now.
    pub fn keypress_mode(&mut self) -> bool {
        let fd = self.tty.as_raw_fd();
        let mut saved = MaybeUninit::<libc::termios>::uninit();
        // SAFETY: `fd` is an open terminal and `saved` is a valid place for
        // tcgetattr to write, which it has done whenever it returns 0.
        let saved = unsafe {
            if libc::tcgetattr(fd, saved.as_mut_ptr()) != 0 {
                return false;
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
            return false;
        }
        self.saved = Some(saved);
        true
    }

    pub fn write(&mut self, text: &str) -> bool {
        self.tty.write_all(text.as_bytes()).is_ok()
    }

    /// Waits for the next byte from the keyboard.
    pub fn read_key(&mut self) -> Option<u8> {
        let mut byte = [0u8; 1];
        matches!(self.tty.read(&mut byte), Ok(1)).then_some(byte[0])
    }

    /// Whether another byte arrives within a moment, as it does for the rest
    /// of an arrow key's sequence but not after Esc pressed alone.
    pub fn more_follows(&self) -> bool {
        let mut poll = libc::pollfd { fd: self.tty.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd is passed, with a count of one.
        unsafe { libc::poll(&mut poll, 1, 50) > 0 }
    }

    pub fn discard_typeahead(&self) {
        // SAFETY: the descriptor is an open terminal for the whole call.
        unsafe { libc::tcflush(self.tty.as_raw_fd(), libc::TCIFLUSH) };
    }

    /// Typing onto the prompt from outside the shell is a Windows console
    /// feature. Here the shell setup puts the command there itself.
    pub fn type_text(&self, _text: &str) -> bool {
        false
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(saved) = &self.saved {
            // SAFETY: restores the settings read from this same terminal.
            unsafe { libc::tcsetattr(self.tty.as_raw_fd(), libc::TCSANOW, saved) };
        }
    }
}
