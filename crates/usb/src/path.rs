//! The way to a device through the hubs, as the xHCI specification wants it (slot context, 6.2.2).

/// More hubs one after the other are not allowed.
const TIERS: u32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Path {
    /// The port at each hub, 4 bits each, the first hub's lowest.
    pub route: u32,
    tier: u32,
    /// Slot and port of the fast hub that speaks slowly to the device; 0 if there is none in between.
    translator: (u8, u8),
}

impl Path {
    /// At a port of the USB controller itself.
    pub const ROOT: Self = Self { route: 0, tier: 0, translator: (0, 0) };

    /// Of a device at `port` of the hub that has this path. `hub`: the hub's slot; `fast`: whether hub and device are high speed.
    /// None if it is too far away.
    pub fn behind(&self, hub: u8, port: u8, fast: (bool, bool)) -> Option<Self> {
        if self.tier == TIERS {
            return None;
        }
        let translator = match fast {
            (_, true) => (0, 0),
            (true, false) => (hub, port),
            (false, false) => self.translator,
        };
        // Hubs with more ports have 15 there.
        Some(Self { route: self.route | (port.min(15) as u32) << (4 * self.tier), tier: self.tier + 1, translator })
    }

    /// The word of the slot context about the translator.
    pub fn translator(&self) -> u32 {
        self.translator.0 as u32 | (self.translator.1 as u32) << 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn through_hubs() {
        // Slot 1 is the hub in the Pi. A slow device, a fast one, and a fast and a slow hub there.
        let at = |port, fast| Path::ROOT.behind(1, port, (true, fast)).unwrap();
        assert_eq!((at(3, false).route, at(3, false).translator()), (3, 0x0301));
        assert_eq!((at(4, true).route, at(4, true).translator()), (4, 0));
        let slow = at(2, true).behind(5, 7, (true, false)).unwrap();
        assert_eq!((slow.route, slow.translator()), (0x72, 0x0705));
        // Behind a slow hub it is still the fast one before it that translates.
        let slow = at(2, false).behind(5, 7, (false, false)).unwrap();
        assert_eq!((slow.route, slow.translator()), (0x72, 0x0201));
    }

    #[test]
    fn ends_after_five() {
        let mut path = Path::ROOT;
        for _ in 0..5 {
            path = path.behind(1, 1, (true, true)).unwrap();
        }
        assert_eq!(path.route, 0x11111);
        assert_eq!(path.behind(1, 1, (true, true)), None);
    }
}
