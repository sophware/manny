//! The terminal on Windows: the console's own input and output, reached
//! through `CONIN$` and `CONOUT$` whatever stdin and stdout are connected to.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::ptr;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{
    FlushConsoleInputBuffer, GetConsoleMode, ReadConsoleW, SetConsoleMode, WriteConsoleInputW, WriteConsoleW,
    ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_MOUSE_INPUT, ENABLE_PROCESSED_INPUT,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, INPUT_RECORD,
    INPUT_RECORD_0, KEY_EVENT, KEY_EVENT_RECORD, KEY_EVENT_RECORD_0,
};

/// The console manny was started in. Dropping it puts back any setting that
/// was changed.
pub struct Terminal {
    input: File,
    output: File,
    saved_input: Option<u32>,
    saved_output: Option<u32>,
}

impl Terminal {
    pub fn open() -> Option<Terminal> {
        let open = |name| OpenOptions::new().read(true).write(true).open(name).ok();
        Some(Terminal { input: open("CONIN$")?, output: open("CONOUT$")?, saved_input: None, saved_output: None })
    }

    fn input(&self) -> HANDLE {
        self.input.as_raw_handle() as HANDLE
    }

    fn output(&self) -> HANDLE {
        self.output.as_raw_handle() as HANDLE
    }

    /// Whether bold, dim and line-clearing sequences can be written to it.
    /// A console only acts on them once it is asked to, so this asks.
    pub fn supports_styles(&mut self) -> bool {
        let mut mode = 0;
        // SAFETY: the handle is this console's output and `mode` is a valid
        // place to write.
        unsafe {
            if GetConsoleMode(self.output(), &mut mode) == 0 {
                return false;
            }
            if mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
                return true;
            }
            if SetConsoleMode(self.output(), mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0 {
                return false;
            }
        }
        self.saved_output = Some(mode);
        true
    }

    /// Switches to single-keypress mode and drops keys typed before now.
    pub fn keypress_mode(&mut self) -> bool {
        let mut mode = 0;
        // No waiting for Enter, no echo, and Ctrl+C arrives as a key so the
        // console is always put back before manny exits. Arrow and function
        // keys send nothing in this mode.
        let off = ENABLE_LINE_INPUT
            | ENABLE_ECHO_INPUT
            | ENABLE_PROCESSED_INPUT
            | ENABLE_VIRTUAL_TERMINAL_INPUT
            | ENABLE_MOUSE_INPUT
            | ENABLE_WINDOW_INPUT;
        // SAFETY: the handle is this console's input and `mode` is a valid
        // place to write.
        unsafe {
            if GetConsoleMode(self.input(), &mut mode) == 0 || SetConsoleMode(self.input(), mode & !off) == 0 {
                return false;
            }
        }
        self.saved_input = Some(mode);
        self.discard_typeahead();
        true
    }

    pub fn write(&mut self, text: &str) -> bool {
        // As UTF-16, so that letters outside the console's code page arrive
        // whole. A bare line feed only moves down when a program such as
        // PSReadLine has asked for that, so each one gets a carriage return.
        let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().collect();
        let mut done = 0;
        while done < units.len() {
            let rest = &units[done..];
            let mut written = 0u32;
            // SAFETY: `rest` is valid for the length passed, and `written`
            // is a valid place to write.
            let ok = unsafe {
                WriteConsoleW(self.output(), rest.as_ptr(), rest.len() as u32, &mut written, ptr::null())
            };
            if ok == 0 || written == 0 {
                return false;
            }
            done += written as usize;
        }
        true
    }

    /// Waits for the next key that types a character. Letters outside ASCII
    /// come back as a byte no key in the list uses.
    pub fn read_key(&mut self) -> Option<u8> {
        let mut unit = 0u16;
        let mut read = 0u32;
        // SAFETY: the buffer holds the one UTF-16 unit asked for, and `read`
        // is a valid place to write.
        let ok = unsafe {
            ReadConsoleW(self.input(), (&mut unit as *mut u16).cast::<c_void>(), 1, &mut read, ptr::null())
        };
        (ok != 0 && read == 1).then(|| u8::try_from(unit).ok().filter(u8::is_ascii).unwrap_or(0xff))
    }

    /// Esc always stands alone here: the keys that send a longer sequence
    /// on other systems send nothing in keypress mode.
    pub fn more_follows(&self) -> bool {
        false
    }

    pub fn discard_typeahead(&self) {
        // SAFETY: the handle is this console's input.
        unsafe { FlushConsoleInputBuffer(self.input()) };
    }

    /// Puts `text` into the console's input as if it had been typed, so the
    /// shell shows it on its next prompt. Nothing that could run it or change
    /// it on the way is sent: text with Enter, Tab or any other control
    /// character in it is refused.
    pub fn type_text(&self, text: &str) -> bool {
        if text.is_empty() || text.chars().any(char::is_control) {
            return false;
        }
        let records: Vec<INPUT_RECORD> = text
            .encode_utf16()
            .flat_map(|unit| [key_event(unit, true), key_event(unit, false)])
            .collect();
        let mut written = 0u32;
        // SAFETY: `records` is valid for the length passed, and `written` is
        // a valid place to write.
        let ok = unsafe { WriteConsoleInputW(self.input(), records.as_ptr(), records.len() as u32, &mut written) };
        ok != 0 && written as usize == records.len()
    }
}

/// A key going down or coming up that types one UTF-16 unit.
fn key_event(unit: u16, down: bool) -> INPUT_RECORD {
    INPUT_RECORD {
        EventType: KEY_EVENT as u16,
        Event: INPUT_RECORD_0 {
            KeyEvent: KEY_EVENT_RECORD {
                bKeyDown: down.into(),
                wRepeatCount: 1,
                wVirtualKeyCode: 0,
                wVirtualScanCode: 0,
                uChar: KEY_EVENT_RECORD_0 { UnicodeChar: unit },
                dwControlKeyState: 0,
            },
        },
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: restores the modes read from these same handles.
        unsafe {
            if let Some(mode) = self.saved_input {
                SetConsoleMode(self.input(), mode);
            }
            if let Some(mode) = self.saved_output {
                SetConsoleMode(self.output(), mode);
            }
        }
    }
}
