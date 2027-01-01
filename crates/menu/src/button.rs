//! What the keys of remotes and keyboards mean here.

use flyback_usb::{Key, PadKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Ok,
    /// The left button of a mouse, or a remote's OK while its pointer is on: where nothing is under a pointer it is the same as `Ok`.
    Click,
    Back,
    /// Opens and closes the menu.
    Main,
    /// The same, by somebody who has no keyboard in the hands.
    Guide,
    /// From the game to the shell, and back to the game.
    Shell,
    /// To the next open game.
    Next,
    /// Pictures from the network, on and off.
    Receive,
    Home,
    /// The box with what there is to know about the picture, on and off.
    Overlay,
    PageUp,
    PageDown,
    Digit(u8),
    /// Of a keyboard, as a capital.
    Letter(u8),
    VolumeUp,
    VolumeDown,
    Mute,
    /// Music goes on, or stops.
    Play,
    /// The right button of a mouse: what else there is. In the menu it goes back.
    Context,
    /// The one in the middle.
    Middle,
    /// X and Y of a controller: only the commander in the shell has a use for them.
    Mark,
    More,
}

impl Button {
    pub fn from_key(key: Key) -> Option<Self> {
        Some(match key {
            Key::Keyboard(0x52) => Self::Up,
            Key::Keyboard(0x51) => Self::Down,
            Key::Keyboard(0x50) => Self::Left,
            Key::Keyboard(0x4F) => Self::Right,
            // Enter, on the keypad too
            Key::Keyboard(0x28 | 0x58) | Key::Consumer(0x41) => Self::Ok,
            Key::Button(0) => Self::Click,
            // Escape, backspace
            Key::Keyboard(0x29 | 0x2A) | Key::Consumer(0x224) => Self::Back,
            // The menu key, which a remote has, too; and F1
            Key::Keyboard(0x65 | 0x3A) => Self::Main,
            Key::Consumer(0x40) => Self::Guide,
            Key::Keyboard(0x4A) | Key::Consumer(0x223) => Self::Home,
            Key::Consumer(0xCF) => Self::Overlay,
            Key::Keyboard(0x4B) => Self::PageUp,
            Key::Keyboard(0x4E) => Self::PageDown,
            Key::Keyboard(usage @ 0x1E..=0x27) => Self::Digit((usage - 0x1D) % 10),
            Key::Keyboard(usage @ 0x04..=0x1D) => Self::Letter(usage - 0x04 + b'A'),
            Key::Button(1) => Self::Context,
            Key::Button(2) => Self::Middle,
            // The one at its side
            Key::Button(3) => Self::Back,
            Key::Consumer(0xE9) => Self::VolumeUp,
            Key::Consumer(0xEA) => Self::VolumeDown,
            Key::Consumer(0xE2) => Self::Mute,
            Key::Consumer(0xCD) => Self::Play,
            Key::Pad(key) => match key {
                PadKey::Up => Self::Up,
                PadKey::Down => Self::Down,
                PadKey::Left => Self::Left,
                PadKey::Right => Self::Right,
                PadKey::Ok => Self::Ok,
                PadKey::Back => Self::Back,
                PadKey::Main => Self::Guide,
                PadKey::Next => Self::Next,
                PadKey::PageUp => Self::PageUp,
                PadKey::PageDown => Self::PageDown,
                PadKey::Mark => Self::Mark,
                PadKey::More => Self::More,
            },
            _ => return None,
        })
    }

    /// A key that goes down with the one with the window: `Hotkeys` says which are Flyback's. The others of those go through the time of a game.
    pub fn with_super(usage: u8) -> Option<Self> {
        match usage {
            // Tab, Escape, space, F1, F10
            0x2B => Some(Self::Next),
            0x29 => Some(Self::Shell),
            0x2C => Some(Self::Main),
            0x3A => Some(Self::Overlay),
            0x43 => Some(Self::Receive),
            _ => None,
        }
    }

    /// While a game runs all other keys are its own: F1 to F12 and Escape, too.
    pub fn in_game(key: Key) -> Option<Self> {
        match key {
            // The menu key: of a remote, and no machine from then has one
            Key::Keyboard(0x65) => Some(Self::Main),
            // Back on a remote
            Key::Consumer(0x224) => Some(Self::Shell),
            Key::Consumer(0x41) => None,
            Key::Consumer(_) | Key::Pad(PadKey::Main | PadKey::Next) => Self::from_key(key),
            _ => None,
        }
    }

    /// While the shell has the keys: a keyboard's are to type with, but for the menu key and F1. A computer that is `called` has a
    /// use for F1, too.
    pub fn in_shell(key: Key, called: bool) -> Option<Self> {
        match key {
            Key::Keyboard(0x3A) if called => None,
            Key::Keyboard(0x65 | 0x3A) => Some(Self::Main),
            Key::Keyboard(_) => None,
            _ => Self::from_key(key),
        }
    }

    /// Whether holding it down repeats it.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right | Self::PageUp | Self::PageDown | Self::VolumeUp | Self::VolumeDown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controllers_have_the_keys_of_the_menu_only() {
        let keys = [PadKey::Up, PadKey::Down, PadKey::Left, PadKey::Right, PadKey::Ok, PadKey::Back, PadKey::Main];
        let wanted = [Button::Up, Button::Down, Button::Left, Button::Right, Button::Ok, Button::Back, Button::Guide];
        assert_eq!(keys.map(|key| Button::from_key(Key::Pad(key))), wanted.map(Some));
        assert_eq!(keys.map(|key| Button::in_game(Key::Pad(key))), [None, None, None, None, None, None, Some(Button::Guide)]);
        assert_eq!([0x3A, 0x65, 0x45].map(|usage| Button::from_key(Key::Keyboard(usage))), [Some(Button::Main), Some(Button::Main), None]);
        // F1, Escape, F10, F11, F12 and the menu key.
        let keys = [0x3A, 0x29, 0x43, 0x44, 0x45, 0x65].map(Key::Keyboard);
        assert_eq!(keys.map(Button::in_game), [None, None, None, None, None, Some(Button::Main)]);
        assert_eq!(keys.map(|key| Button::in_shell(key, false)), [Some(Button::Main), None, None, None, None, Some(Button::Main)]);
        assert_eq!(keys.map(|key| Button::in_shell(key, true)), [None, None, None, None, None, Some(Button::Main)]);
    }
}
