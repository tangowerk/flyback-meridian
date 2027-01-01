//! A computer whose whole memory is in use still has room for its state, in the part of a guest's memory that the kernel leaves it.

/// The kernel's own heap, for the thread that is in the room: whether there is enough depends on where things are, not only on how much it is.
mod inside {
    use luneo_beam_heap::Heap;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::ptr::{NonNull, null_mut};
    use std::sync::Mutex;

    struct Room(Mutex<(Heap, usize)>);

    thread_local! {
        static INSIDE: Cell<bool> = const { Cell::new(false) };
    }

    // SAFETY: the heap's own word for what is in the room, the system's for the rest.
    unsafe impl GlobalAlloc for Room {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if !INSIDE.get() {
                return unsafe { System.alloc(layout) };
            }
            self.0.lock().unwrap().0.allocate(layout).map_or(null_mut(), |p| p.as_ptr())
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
            let mut room = self.0.lock().unwrap();
            if (room.1..room.1 + super::ROOM).contains(&(at as usize)) {
                unsafe { room.0.deallocate(NonNull::new_unchecked(at), layout) };
            } else {
                drop(room);
                unsafe { System.dealloc(at, layout) };
            }
        }
    }

    #[global_allocator]
    static HEAP: Room = Room(Mutex::new((Heap::empty(), 0)));

    /// Once. Everything that `work` takes is in the room, and gone afterwards.
    pub fn run(work: impl FnOnce()) {
        let layout = Layout::from_size_align(super::ROOM, 4096).unwrap();
        // SAFETY: never given back.
        let at = unsafe { System.alloc(layout) };
        {
            let mut room = HEAP.0.lock().unwrap();
            unsafe { room.0.init(at, super::ROOM) };
            room.1 = at as usize;
        }
        INSIDE.set(true);
        work();
        INSIDE.set(false);
    }

    pub fn used() -> usize {
        HEAP.0.lock().unwrap().0.used()
    }
}

use luneo_beam_app::{BLOCK, MADE, SMALL_ROOM};
use luneo_beam_emu::answer::{Answer, Bytes, MOST_STATE, Report};
use luneo_beam_emu::ask::{Ask, Look, Start};
use luneo_beam_emu::desk::{Desk, Host};
use luneo_beam_emu::{Alone, Crew, Input, JOURNAL, System, Told, Wish, all};
use luneo_beam_emu_check::{roms, samples};
use std::cell::Cell;

/// What a small room leaves to an app from a file: without its program, one block (crates/apps/small.ld), its data and the memory for code. One that is
/// built in has nearly 2 MB more.
const ROOM: usize = SMALL_ROOM - BLOCK - 4096 - MADE;

struct Here {
    clock: Cell<u64>,
    /// Outside of the room, as the kernel has it.
    canvas: *mut [u32],
}

impl Host for Here {
    fn canvas(&self, _: usize, pixels: usize) -> Option<&'static mut [u32]> {
        // SAFETY: leaked, and nobody keeps one until the next is asked for.
        unsafe { &mut *self.canvas }.get_mut(..pixels)
    }

    fn micros(&self) -> u64 {
        self.clock.set(self.clock.get() + 1000);
        self.clock.get()
    }

    fn used(&self) -> usize {
        0
    }

    fn free(&self) -> usize {
        32 << 20
    }

    fn crew(&self) -> &dyn Crew {
        &Alone
    }
}

fn put(ask: &Ask) -> Vec<u8> {
    let mut out = Vec::with_capacity(ask.len());
    ask.put(&mut out);
    out
}

fn told(wish: Wish, image: &[u8]) -> Told {
    match wish {
        Wish::Names => Told::Names(vec![("Game.IMG".into(), image.len() as u64)]),
        Wish::Journal => Told::Journal { size: 8 << 20, whose: 1, seed: 1, note: String::new() },
        Wish::Read { file, from, len } => Told::Read(if file == JOURNAL { vec![0; len] } else { image[from as usize..][..len].to_vec() }),
        _ => Told::Written,
    }
}

/// As the kernel does it: what was large is given back before the next answer.
fn ask(desk: &mut Desk, asked: &[u8], host: &Here, out: &mut Vec<u8>) {
    *out = Vec::new();
    desk.answer(asked, host, out);
}

fn report(desk: &mut Desk, asked: &[u8], host: &Here, out: &mut Vec<u8>) -> Report {
    ask(desk, asked, host, out);
    Report::get(&mut Bytes::new(out)).unwrap()
}

#[test]
fn a_full_computer_has_room_for_its_state() {
    let (image, all_roms) = (samples(System::Pc).remove(0).1, roms());
    let roms = System::Pc.roms().iter().filter_map(|rom| Some((rom, all_roms.get(rom)?))).collect();
    let load = put(&Ask::Load(Start { system: System::Pc, name: "Game.IMG", disks: vec![&[]], first: 0, options: vec![], roms, state: None, changes: None, words: "" }));
    let host = Here { clock: Cell::new(0), canvas: vec![0; 1 << 20].leak() };
    let mut size = 0;
    let mut used = 0;
    inside::run(|| {
        let (mut desk, mut out) = (Desk::new(all), Vec::new());
        report(&mut desk, &load, &host, &mut out).done.unwrap();
        let mut answer = None;
        for _ in 0..300 {
            let picture = put(&Ask::Picture { input: Input::default(), rate: 48_000, drive_sound: 0, side: 0, told: answer.take() });
            answer = report(&mut desk, &picture, &host, &mut out).wish.map(|wish| told(wish, &image));
        }
        // This program reads next to nothing. A game's disk has 1 MB in pieces, and half of one that is still to be written.
        let _disk: Vec<Vec<u8>> = (0..24).map(|_| vec![1; 64 << 10]).collect();
        let piece = [0xA5; 16 << 10];
        for from in (1 << 20..8 << 20).step_by(piece.len()) {
            ask(&mut desk, &put(&Ask::Look(Look::Write { path: "memory", from, data: &piece })), &host, &mut out);
        }
        for _ in 0..3 {
            ask(&mut desk, &put(&Ask::State), &host, &mut out);
            let mut bytes = Bytes::new(&out);
            assert_eq!(bool::get(&mut bytes), Some(true));
            size = bytes.slice(MOST_STATE).unwrap().len();
            assert!(size > 7 << 20 && size + 9 == out.len(), "{size}");
            used = inside::used();
        }
    });
    println!("{} KB in use with a state of {} KB", used >> 10, size >> 10);
}
