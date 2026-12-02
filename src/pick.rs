//! Choosing one of several commands with a single keypress.
//!
//! The list is drawn on the terminal itself, not on stdout, so stdout stays
//! free for the command that was chosen.

use std::env;

#[cfg_attr(windows, path = "pick/windows.rs")]
#[cfg_attr(not(windows), path = "pick/unix.rs")]
mod terminal;

use terminal::Terminal;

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

fn styled(terminal: &mut Terminal) -> bool {
    env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()) && terminal.supports_styles()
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

/// Throws away keys typed while the answer was on its way. The command is
/// about to land on a prompt where Enter runs it, and an Enter pressed before
/// the command could be read must not be the one that does.
pub fn discard_typeahead() {
    if let Some(terminal) = Terminal::open() {
        terminal.discard_typeahead();
    }
}

/// Types the command onto the prompt the shell is about to show, where the
/// terminal lets a program do that. False means it is still to be printed.
pub fn type_onto_prompt(command: &str) -> bool {
    Terminal::open().is_some_and(|terminal| terminal.type_text(command))
}

/// Shows the commands as a numbered list and waits for one keypress.
pub fn choose(commands: &[String]) -> Choice {
    let Some(mut terminal) = Terminal::open() else { return Choice::NoTerminal };
    if !terminal.keypress_mode() {
        return Choice::NoTerminal;
    }
    let styled = styled(&mut terminal);
    if !terminal.write(&menu(commands, styled)) {
        return Choice::NoTerminal;
    }

    let choice = loop {
        let Some(byte) = terminal.read_key() else { break Choice::Cancelled };
        match key(byte, commands.len()) {
            Key::Pick(index) => break Choice::Picked(index),
            Key::Cancel => break Choice::Cancelled,
            Key::Escape if !terminal.more_follows() => break Choice::Cancelled,
            Key::Escape => while terminal.more_follows() && terminal.read_key().is_some() {},
            Key::Ignore => {}
        }
    };
    // Clear the hint so the prompt that follows starts on a clean line.
    terminal.write(if styled { "\r\x1b[2K" } else { "\n" });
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
