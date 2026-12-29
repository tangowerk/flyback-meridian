//! The kinds of drives, as numbers. Made up by ear and by what is known of the mechanics, not measured from a recording. Levels are parts of
//! 9300 at `normal`. A TV set's speaker gives hardly anything below 200 Hz: what is to be heard there needs a part above.

/// Something that rings when it is hit: so high, for so long until a third is left, so loud.
pub struct Ring {
    pub hz: u16,
    /// Hundredths of a millisecond.
    pub fades: u16,
    pub level: u16,
}

pub struct Kind {
    /// Of the disk, a minute.
    pub turns: u16,
    /// Milliseconds until the motor is at its speed, and until it stands again.
    pub up: u16,
    pub down: u16,
    /// Tones of the motor at full speed: Hz and level.
    pub hum: [(u16, u16); 2],
    /// The rush of the air and of the disk in its jacket: a wide band of noise.
    pub rush: Ring,
    /// How much of the rush comes and goes with every turn, in 256ths.
    pub sway: u16,
    /// Microseconds from one step to the next, for machines that only tell where the head is, and the least that the mechanics can follow.
    pub step: u32,
    pub least: u32,
    /// A step of the head, and how loud the scratch in it is, which makes the highest one ring.
    pub click: [Ring; 3],
    pub scratch: u16,
    /// The head against its stop.
    pub bump: [Ring; 3],
    /// A disk goes in; going out it is half as loud.
    pub clunk: [Ring; 3],
}

const fn ring(hz: u16, fades: u16, level: u16) -> Ring {
    Ring { hz, fades, level }
}

/// 3.5 inches, 80 tracks, the motor directly under the disk: a light, hard click and a soft rush.
pub static AMIGA: Kind = Kind {
    turns: 300,
    up: 400,
    down: 300,
    hum: [(150, 300), (450, 260)],
    rush: ring(900, 45, 1800),
    sway: 90,
    step: 3000,
    least: 1500,
    click: [ring(170, 900, 1500), ring(680, 450, 1100), ring(2400, 150, 1300)],
    scratch: 500,
    bump: [ring(130, 1200, 2200), ring(520, 700, 1500), ring(1900, 200, 1500)],
    clunk: [ring(110, 1800, 2600), ring(430, 1100, 1900), ring(1500, 350, 1500)],
};

/// 5.25 inches, 35 tracks in half steps, a heavy head on a steel band: a deep knock for each step, and the rattle at the stop.
pub static C1541: Kind = Kind {
    turns: 300,
    up: 500,
    down: 700,
    hum: [(100, 450), (300, 320)],
    rush: ring(520, 60, 1600),
    sway: 150,
    step: 15_000,
    least: 1500,
    click: [ring(95, 1500, 1700), ring(330, 700, 1600), ring(1250, 200, 1200)],
    scratch: 300,
    bump: [ring(75, 2200, 3600), ring(410, 1100, 2800), ring(1700, 300, 2000)],
    clunk: [ring(90, 2000, 2400), ring(370, 900, 2000), ring(1100, 300, 1200)],
};
