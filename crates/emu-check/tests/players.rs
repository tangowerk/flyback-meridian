//! Two people at one machine: whose joystick is where. (The C64's two ports: `joysticks_and_keys_arrive` in emu.rs.)

use luneo_beam_emu::{Emulator, Game, Input, Mouse, Pad, System};
use luneo_beam_emu_check::{amiga::{Kind, disk}, roms};

/// Three pictures for each input, and the last picture. The program shows what the ports say.
fn shown(e: &mut Emulator, state: &[u8], inputs: &[Input]) -> Vec<u32> {
    e.load_state(state).unwrap();
    for input in inputs {
        // A mouse goes only once.
        let still = Input { mouse: Mouse { x: 0, y: 0, ..input.mouse }, ..*input };
        [input, &still, &still].into_iter().for_each(|i| e.run_frame(i, &mut Vec::new()));
    }
    let v = e.video();
    let mut all = vec![0; v.width * v.height];
    all.chunks_exact_mut(v.width).enumerate().for_each(|(y, line)| e.line(y, line));
    all
}

#[test]
fn the_second_pad_and_the_mouse_share_a_port() {
    let game = Game { name: "a.adf", disks: &[&disk(Kind::Plain)], first: 0, options: &[] };
    let mut e = Emulator::load_game(System::Amiga, &game, &roms(), 48_000, None).unwrap();
    (0..100).for_each(|_| e.run_frame(&Input::default(), &mut Vec::new()));
    let state = e.save_state();
    let mut see = |inputs: &[Input]| shown(&mut e, &state, inputs);

    let idle = Input::default;
    let first = |pad| Input { pads: [pad, Pad::default()], ..idle() };
    let second = |pad| Input { pads: [Pad::default(), pad], ..idle() };
    let mouse = |x, left| Input { mouse: Mouse { x, left, ..Mouse::default() }, ..idle() };
    let nothing = see(&[idle()]);
    // Each button is seen, and at another place when the other one has it.
    for pad in [Pad::UP, Pad::DOWN, Pad::LEFT, Pad::RIGHT, Pad::FIRE, Pad::EAST] {
        let (one, two) = (see(&[first(pad)]), see(&[second(pad)]));
        assert!(one != nothing && two != nothing && one != two, "{pad:?}");
        assert!(see(&[Input { pads: [pad, pad], ..idle() }]) != one, "{pad:?}");
    }
    assert!(see(&[mouse(5, false)]) != nothing);
    // The same switch: the mouse's left button and the second one's fire.
    assert!(see(&[second(Pad::FIRE)]) == see(&[mouse(0, true)]));
    // Whoever has had the pad in hand keeps the port, and the mouse takes it back where it was.
    assert!(see(&[mouse(5, false), second(Pad::RIGHT), idle()]) == see(&[idle(), idle(), idle()]));
    assert!(see(&[mouse(5, false), second(Pad::RIGHT), mouse(1, false)]) == see(&[mouse(5, false), idle(), mouse(1, false)]));
    // The first one has nothing to do with that.
    assert!(see(&[mouse(5, false), first(Pad::RIGHT), idle()]) == see(&[mouse(5, false), idle(), idle()]));
}
