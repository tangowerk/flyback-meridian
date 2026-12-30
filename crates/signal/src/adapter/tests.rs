use super::*;

/// Volts at the pins, as resistors make them.
#[derive(Clone)]
struct Board {
    /// Of each colour from the lowest bit on, in ohms, if there is an adapter.
    ladder: Option<[f64; 6]>,
    /// Where each colour ends.
    end: Option<f64>,
    /// The first pin of each colour.
    colours: [u32; 3],
    /// Pins that something else holds.
    high: u32,
    low: u32,
    /// The chip's own resistors, and from where on a level counts as high.
    pull: f64,
    limit: f64,
    up: u32,
    looks: u32,
}

const LADDER: [f64; 6] = [16e3, 8e3, 4e3, 2e3, 1e3, 499.0];

impl Board {
    fn new(ladder: Option<[f64; 6]>, end: Option<f64>) -> Self {
        Self { ladder, end, colours: COLOURS, high: 0, low: 0, pull: 50e3, limit: 1.4, up: 0, looks: 0 }
    }

    /// What holds the pin apart from the ladder: volts, and through how many ohms.
    fn held(&self, pin: u32) -> (f64, f64) {
        match () {
            _ if self.high >> pin & 1 == 1 => (3.3, 50.0),
            _ if self.low >> pin & 1 == 1 => (0.0, 50.0),
            _ => ((self.up >> pin & 1) as f64 * 3.3, self.pull),
        }
    }

    fn volts(&self, pin: u32) -> f64 {
        let (own, through) = self.held(pin);
        let colour = self.colours.iter().find(|&&first| (first..first + 6).contains(&pin));
        let (Some(ladder), Some(&first)) = (self.ladder, colour) else { return own };
        let (mut amps, mut siemens) = (0.0, self.end.map_or(0.0, |ohms| 1.0 / ohms));
        for (i, ohms) in ladder.iter().enumerate() {
            let (volts, through) = self.held(first + i as u32);
            amps += volts / (through + ohms);
            siemens += 1.0 / (through + ohms);
        }
        let (middle, ohms) = (amps / siemens, ladder[(pin - first) as usize]);
        middle + (own - middle) * ohms / (ohms + through)
    }
}

impl Pins for Board {
    fn pull(&mut self, up: u32) {
        assert_eq!(up & !ALL, 0, "a pin that isn't ours");
        self.up = up;
    }

    fn levels(&mut self) -> u32 {
        self.looks += 1;
        (0..28).map(|pin| ((self.volts(pin) > self.limit) as u32) << pin).sum()
    }
}

/// As far as chips differ: their resistors, and the level that counts as high.
fn chips(board: Board) -> impl Iterator<Item = Board> {
    [33e3, 50e3, 73e3].into_iter().flat_map(move |pull| {
        let board = board.clone();
        [1.0, 1.4, 1.8].map(|limit| Board { pull, limit, ..board.clone() })
    })
}

#[test]
fn an_adapter_is_found_with_and_without_a_tv_set() {
    for mut board in chips(Board::new(Some(LADDER), Some(75.0))) {
        assert_eq!(look(&mut board), Found::Adapter { tv: true });
        assert!(board.looks <= 18);
    }
    for mut board in chips(Board::new(Some(LADDER), None)) {
        assert_eq!(look(&mut board), Found::Adapter { tv: false }, "{} {}", board.pull, board.limit);
    }
}

#[test]
fn bare_pins_are_nothing() {
    for mut board in chips(Board::new(None, None)) {
        assert_eq!(look(&mut board), Found::Nothing);
    }
}

#[test]
fn the_logs_adapter_doesnt_matter() {
    for (ladder, end, found) in
        [(None, None, Found::Nothing), (Some(LADDER), None, Found::Adapter { tv: false }), (Some(LADDER), Some(75.0), Found::Adapter { tv: true })]
    {
        let mut board = Board { high: 1 << 15, ..Board::new(ladder, end) };
        assert_eq!(look(&mut board), found);
    }
}

/// The Pi was switched on before the SCART plug was in: that is no cable, before and after.
#[test]
fn a_plug_that_is_out_is_no_cable() {
    for mut board in chips(Board::new(Some(LADDER), None)) {
        // Why the log's own output has to let go: what it sends comes back through the resistors.
        let mut sends = Board { high: 1 << 14, ..board.clone() };
        assert!(cable(&mut sends));
        assert!(!cable(&mut board));
        assert_eq!(look(&mut board), Found::Adapter { tv: false });
        board.end = Some(75.0);
        assert!(!cable(&mut board));
        assert_eq!(look(&mut board), Found::Adapter { tv: true });
    }
}

#[test]
fn a_cable_is_found_beside_everything() {
    for (ladder, end) in [(None, None), (Some(LADDER), None), (Some(LADDER), Some(75.0))] {
        for mut board in chips(Board::new(ladder, end)) {
            assert!(!cable(&mut board));
            // Plugged in later, and taken away again.
            board.high = 1 << 15;
            assert!(cable(&mut board));
            board.high = 0;
            assert!(!cable(&mut board));
        }
    }
}

/// A byte of zeros is low for 78 us.
#[test]
fn a_cable_that_sends_is_a_cable() {
    struct Sends(usize);
    impl Pins for Sends {
        fn pull(&mut self, _: u32) {
            self.0 += 1;
        }
        fn levels(&mut self) -> u32 {
            if self.0 < 4 { 0 } else { 1 << 15 }
        }
    }
    assert!(cable(&mut Sends(0)));
}

/// RGB-Pi and others have green on 12 to 17 and red on 20 to 25: our signal would be wrong there.
#[test]
fn another_wiring_is_not_ours() {
    for end in [None, Some(75.0)] {
        for board in chips(Board { colours: [4, 12, 20], ..Board::new(Some(LADDER), end) }) {
            assert_eq!(look(&mut { board }), Found::Other);
        }
    }
}

#[test]
fn whatever_holds_pins_is_something_else() {
    for pin in 4..=21 {
        for ladder in [None, Some(LADDER)] {
            let found = look(&mut Board { high: 1 << pin, ..Board::new(ladder, None) });
            // Green isn't asked when it may be the log's adapter: the other two colours say enough.
            let green = found == Found::Adapter { tv: false } && ladder.is_some() && (10..16).contains(&pin);
            assert!(found == Found::Other || green || pin == 15 && found == Found::Nothing, "{pin} {found:?}");
        }
        // Buttons that are held down, or a board that pulls down some of its pins.
        let found = look(&mut Board { low: 1 << pin, ..Board::new(None, None) });
        assert_eq!(found, if (pin - 4) % 6 < 2 { Found::Nothing } else { Found::Other }, "{pin}");
    }
}

/// Levels that come and go are a signal of somebody else's.
#[test]
fn a_restless_pin_is_something_else() {
    struct Restless(u32, u32);
    impl Pins for Restless {
        fn pull(&mut self, up: u32) {
            self.0 = up;
        }
        fn levels(&mut self) -> u32 {
            self.1 += 1;
            if self.1 > 7 { 0 } else { self.0 }
        }
    }
    assert_eq!(look(&mut Restless(0, 0)), Found::Other);
}
