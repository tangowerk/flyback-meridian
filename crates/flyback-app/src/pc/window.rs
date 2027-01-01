//! The window, with keys and mouse as Flyback gives them to an app.

use std::time::{Duration, Instant};
use std::{format, println, string::{String, ToString}, thread, vec, vec::Vec};

use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};

use super::{About, Args, Player, RATE, Sound, press};
use crate::{App, Input, Mouse, Pad, Video};

/// As a TV set: 4:3.
const SIDE: (usize, usize) = (960, 720);
/// The pictures of sound that lie ready before the first one is shown: a PC does other things, too.
const AHEAD: usize = 3;

/// The place of each key on a USB keyboard. A PC tells what is printed on it instead, so with a German one Y and Z are the wrong way round.
fn usage(key: Key) -> Option<u8> {
    use Key::*;
    // Those that follow one another there and here.
    for (first, last, place) in [(A, Z, 0x04), (Key1, Key9, 0x1E), (F1, F12, 0x3A), (NumPad1, NumPad9, 0x59)] {
        if (first as u8..=last as u8).contains(&(key as u8)) {
            return Some(place + (key as u8 - first as u8));
        }
    }
    Some(match key {
        Key0 => 0x27,
        Enter => 0x28,
        Escape => 0x29,
        Backspace => 0x2A,
        Tab => 0x2B,
        Space => 0x2C,
        Minus => 0x2D,
        Equal => 0x2E,
        LeftBracket => 0x2F,
        RightBracket => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Apostrophe => 0x34,
        Backquote => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        CapsLock => 0x39,
        ScrollLock => 0x47,
        Pause => 0x48,
        Insert => 0x49,
        Home => 0x4A,
        PageUp => 0x4B,
        Delete => 0x4C,
        End => 0x4D,
        PageDown => 0x4E,
        Right => 0x4F,
        Left => 0x50,
        Down => 0x51,
        Up => 0x52,
        NumLock => 0x53,
        NumPadSlash => 0x54,
        NumPadAsterisk => 0x55,
        NumPadMinus => 0x56,
        NumPadPlus => 0x57,
        NumPadEnter => 0x58,
        NumPad0 => 0x62,
        NumPadDot => 0x63,
        Menu => 0x65,
        LeftCtrl => 0xE0,
        LeftShift => 0xE1,
        LeftAlt => 0xE2,
        LeftSuper => 0xE3,
        RightCtrl => 0xE4,
        RightShift => 0xE5,
        RightAlt => 0xE6,
        RightSuper => 0xE7,
        _ => return None,
    })
}

/// With `--pad`.
fn button(key: Key) -> Option<Pad> {
    Some(match key {
        Key::Up => Pad::UP,
        Key::Down => Pad::DOWN,
        Key::Left => Pad::LEFT,
        Key::Right => Pad::RIGHT,
        Key::Y | Key::Z => Pad::FIRE,
        Key::X => Pad::EAST,
        Key::C => Pad::WEST,
        Key::V => Pad::NORTH,
        Key::Q => Pad::L,
        Key::W => Pad::R,
        Key::Enter => Pad::START,
        Key::Tab => Pad::SELECT,
        _ => return None,
    })
}

/// The picture as large as it fits, 4:3, and black around it.
fn lay(picture: &[u32], width: usize, to: &mut [u32], (w, h): (usize, usize)) {
    let height = picture.len() / width;
    let (wide, high) = if w * 3 > h * 4 { (h * 4 / 3, h) } else { (w, w * 3 / 4) };
    let (left, top) = ((w - wide) / 2, (h - high) / 2);
    to.fill(0);
    for (y, line) in to.chunks_exact_mut(w).skip(top).take(high).enumerate() {
        let from = &picture[y * height / high * width..][..width];
        line[left..left + wide].iter_mut().enumerate().for_each(|(x, p)| *p = from[x * width / wide]);
    }
}

pub(super) fn show<A: App>(player: &mut Player<A>, about: &About, args: &Args, sound: &mut Sound) -> Result<(), String> {
    let mut window = Window::new(&format!("{} (as on Flyback)", about.title), SIDE.0, SIDE.1, WindowOptions { resize: true, ..WindowOptions::default() }).map_err(|e| e.to_string())?;
    let mut buffer = Vec::new();
    let mut kept = None;
    let mut mouse: Option<(f32, f32)> = None;
    let mut next = Instant::now();
    sound.hear(&vec![[0; 2]; RATE as usize / 50 * AHEAD]);
    while window.is_open() {
        let mut input = Input::default();
        for key in window.get_keys() {
            match button(key).filter(|_| args.pad) {
                Some(button) => input.pads[0] = input.pads[0] | button,
                None => usage(key).filter(|_| !matches!(key, Key::F5 | Key::F9)).into_iter().for_each(|k| input.keys.set(k, true)),
            }
        }
        let now = window.get_unscaled_mouse_pos(MouseMode::Pass);
        let way = now.zip(mouse).map_or((0.0, 0.0), |(now, before)| (now.0 - before.0, now.1 - before.1));
        mouse = now;
        let down = |b| window.get_mouse_down(b);
        // How much a notch is depends on the desktop.
        let wheel = window.get_scroll_wheel().map_or(0, |(_, y)| if y == 0.0 { 0 } else { y.signum() as i16 });
        input.mouse = Mouse { x: way.0 as i16, y: way.1 as i16, wheel, left: down(MouseButton::Left), right: down(MouseButton::Right), middle: down(MouseButton::Middle) };
        if window.is_key_pressed(Key::F5, KeyRepeat::No) {
            kept = player.keep();
            println!("kept: {} KB", kept.as_ref().map_or(0, Vec::len).div_ceil(1024));
        }
        if window.is_key_pressed(Key::F9, KeyRepeat::No)
            && let Some(state) = &kept
        {
            player.restore(state)?;
        }
        press(&args.press, player.count + 1, &mut input);
        let (report, picture) = player.picture(input, RATE)?;
        sound.hear(&report.sound);
        if let Some(why) = report.facts.failed {
            return Err(why);
        }
        let video = report.video.unwrap_or(Video::PAL);
        let size = window.get_size();
        buffer.resize(size.0 * size.1, 0);
        lay(picture, video.width, &mut buffer, size);
        window.update_with_buffer(&buffer, size.0, size.1).map_err(|e| e.to_string())?;
        if report.facts.over {
            break;
        }
        next += Duration::from_secs_f64(video.ticks as f64 / video.clock as f64);
        match next.checked_duration_since(Instant::now()) {
            Some(rest) => thread::sleep(rest),
            // Too late: from here on.
            None => next = Instant::now(),
        }
    }
    Ok(())
}
