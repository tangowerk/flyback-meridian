//! The one output that a device has from its start to the next: a CRT at an adapter on the pins, or a display over HDMI.

use crate::adapter::Found;
use core::fmt;
use luneo_beam_proto::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Crt,
    Hdmi,
}

/// The same in words, as in config.txt and in the shell.
const NAMES: [(&str, Output); 2] = [("crt", Output::Crt), ("hdmi", Output::Hdmi)];

impl Output {
    pub fn from_name(name: &str) -> Option<Self> {
        NAMES.iter().find(|(n, _)| *n == name).map(|(_, output)| *output)
    }

    pub fn name(self) -> &'static str {
        NAMES[self as usize].0
    }

    pub fn of(mode: Mode) -> Self {
        if mode.is_scart() { Self::Crt } else { Self::Hdmi }
    }

    /// What it begins with if nobody has said anything.
    pub fn standard(self) -> Mode {
        match self {
            Self::Crt => Mode::SCART_576I50,
            Self::Hdmi => Mode::Hdmi480p60,
        }
    }
}

/// What the output of this start goes by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Said {
    /// `# output` in config.txt.
    pub output: Option<Output>,
    /// `# start` in config.txt.
    pub start: Option<Mode>,
    /// The mode to begin with that was chosen in the menu.
    pub chosen: Option<Mode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A line in config.txt says so.
    Line,
    /// Cards from before there was such a line have a mode there, which said it, and the menu's went before it.
    Start,
    /// By what is on the pins.
    Pins,
}

/// The output of this start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub output: Output,
    pub why: Why,
    pub found: Found,
}

impl Chosen {
    /// The output that stays whatever is on the pins at the next start.
    pub fn fixed(&self) -> Option<Output> {
        (self.why != Why::Pins).then_some(self.output)
    }
}

impl fmt::Display for Chosen {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let name = match self.output {
            Output::Crt => "CRT",
            Output::Hdmi => "HDMI",
        };
        match (self.why, self.found) {
            (Why::Line | Why::Start, _) => write!(f, "{name}, fixed"),
            (Why::Pins, Found::Adapter { .. }) => write!(f, "{name}, adapter found"),
            (Why::Pins, Found::Nothing) => write!(f, "{name}, no adapter"),
            (Why::Pins, Found::Other) => write!(f, "{name}, pins unclear"),
        }
    }
}

/// The output, and the mode to begin with.
pub fn choose(said: Said, found: Found) -> (Chosen, Mode) {
    let (output, why) = match (said.output, said.start) {
        (Some(output), _) => (output, Why::Line),
        (None, Some(start)) => (Output::of(said.chosen.unwrap_or(start)), Why::Start),
        (None, None) => (if matches!(found, Found::Adapter { .. }) { Output::Crt } else { Output::Hdmi }, Why::Pins),
    };
    // One of the other output counts for nothing.
    let mode = [said.chosen, said.start].into_iter().flatten().find(|m| Output::of(*m) == output).unwrap_or(output.standard());
    (Chosen { output, why, found }, mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADAPTER: Found = Found::Adapter { tv: true };

    fn mode(name: &str) -> Option<Mode> {
        (!name.is_empty()).then(|| Mode::from_name(name).unwrap())
    }

    fn chosen(output: &str, start: &str, menu: &str, found: Found) -> (Output, &'static str) {
        let (Chosen { output, .. }, mode) = choose(Said { output: Output::from_name(output), start: mode(start), chosen: mode(menu) }, found);
        assert_eq!(Output::of(mode), output);
        (output, mode.name().unwrap())
    }

    #[test]
    fn without_a_line_the_adapter_decides() {
        assert_eq!(chosen("", "", "", ADAPTER), (Output::Crt, "576i50"));
        assert_eq!(chosen("", "", "", Found::Adapter { tv: false }), (Output::Crt, "576i50"));
        assert_eq!(chosen("", "", "", Found::Nothing), (Output::Hdmi, "480p60"));
        // Never a signal to pins with something unknown on them, unless somebody says so.
        assert_eq!(chosen("", "", "", Found::Other), (Output::Hdmi, "480p60"));
        // The menu's mode is for its own output only: with the adapter gone it is HDMI.
        assert_eq!(chosen("", "", "288p50", ADAPTER), (Output::Crt, "288p50"));
        assert_eq!(chosen("", "", "288p50", Found::Nothing), (Output::Hdmi, "480p60"));
        assert_eq!(chosen("", "", "720p50", Found::Nothing), (Output::Hdmi, "720p50"));
    }

    #[test]
    fn a_line_goes_before_everything() {
        for found in [ADAPTER, Found::Nothing, Found::Other] {
            assert_eq!(chosen("crt", "", "", found), (Output::Crt, "576i50"));
            assert_eq!(chosen("hdmi", "576i50", "288p50", found), (Output::Hdmi, "480p60"));
            assert_eq!(chosen("crt", "480i60", "720p60", found), (Output::Crt, "480i60"));
        }
    }

    #[test]
    fn older_cards_start_as_before() {
        for found in [ADAPTER, Found::Nothing, Found::Other] {
            assert_eq!(chosen("", "480p60", "", found), (Output::Hdmi, "480p60"));
            assert_eq!(chosen("", "576i50", "", found), (Output::Crt, "576i50"));
            assert_eq!(chosen("", "480p60", "240p60", found), (Output::Crt, "240p60"));
            assert_eq!(chosen("", "576i50", "720p50", found), (Output::Hdmi, "720p50"));
        }
    }

    #[test]
    fn names_come_back() {
        for output in [Output::Crt, Output::Hdmi] {
            assert_eq!(Output::from_name(output.name()), Some(output));
        }
        assert_eq!(Output::from_name("CRT "), None);
    }
}
