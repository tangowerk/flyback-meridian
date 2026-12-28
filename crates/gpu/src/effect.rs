//! The effects, their controls, and what the shaders get for them.

/// Numbers a shader takes: the uniforms frame, amount and more in shaders/common.glsl.
pub const VALUES: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effect {
    /// Drawn by the CPU, as is everything when the graphics chip doesn't work.
    #[default]
    Off,
    Tube,
    Monitor,
    Scanlines,
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Bend,
    Lines,
    Glow,
    Mask,
    Sharpness,
    Light,
}

/// An effect and how strong everything in it is, in percent, in the order of `Control::ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub effect: Effect,
    pub controls: [u8; Control::ALL.len()],
}

impl Control {
    pub const ALL: [Self; 6] = [Self::Bend, Self::Lines, Self::Glow, Self::Mask, Self::Sharpness, Self::Light];

    pub fn name(self) -> &'static str {
        match self {
            Self::Bend => "Curvature",
            Self::Lines => "Lines",
            Self::Glow => "Glow",
            Self::Mask => "Mask",
            Self::Sharpness => "Sharpness",
            Self::Light => "Light",
        }
    }
}

impl Effect {
    pub const ALL: [Self; 5] = [Self::Off, Self::Tube, Self::Monitor, Self::Scanlines, Self::Soft];

    /// In the menu and in the settings on the card.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Tube => "Tube",
            Self::Monitor => "Monitor",
            Self::Scanlines => "Scanlines",
            Self::Soft => "Soft",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }

    /// Those that change something in this effect.
    pub fn controls(self) -> &'static [Control] {
        use Control::*;
        match self {
            Self::Off => &[],
            Self::Tube => &Control::ALL,
            Self::Monitor => &[Bend, Lines, Mask, Sharpness, Light],
            Self::Scanlines => &[Lines, Sharpness, Light],
            Self::Soft => &[Sharpness, Light],
        }
    }

    pub fn standard(self) -> Look {
        let controls = match self {
            Self::Off => [0; 6],
            Self::Tube => [50, 80, 50, 40, 40, 50],
            Self::Monitor => [15, 70, 0, 30, 60, 50],
            Self::Scanlines => [0, 60, 0, 0, 80, 50],
            Self::Soft => [0, 0, 0, 0, 50, 50],
        };
        Look { effect: self, controls }
    }
}

impl Look {
    fn share(&self, control: Control) -> f32 {
        f32::from(self.controls[control as usize].min(100)) / 100.0
    }

    /// For a picture of `picture` pixels that fills a 4:3 screen, on one of `screen` pixels that is 16:9.
    pub fn values(&self, picture: (usize, usize), screen: (usize, usize)) -> [f32; VALUES] {
        // Below about two lines of the screen for one of the picture the gaps would come and go in bands.
        let room = (screen.1 as f32 / picture.1 as f32 - 1.2).clamp(0.0, 1.0);
        let (lines, mask) = (self.share(Control::Lines) * room, self.share(Control::Mask) * 0.5);
        let glow = self.share(Control::Glow) * 0.1;
        // What the gaps take away and the glow of four places adds is made up for: only one control is for the light.
        let light = (0.4 + self.share(Control::Light) * 1.2) * (1.0 + lines * 0.4) / (1.0 + glow * 4.0);
        [
            picture.0 as f32,
            picture.1 as f32,
            4.0 / 3.0,
            1.0,
            self.share(Control::Bend) * 0.04,
            lines,
            glow,
            mask,
            light,
            1.0 + self.share(Control::Sharpness) * 5.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standards_only_set_what_is_there() {
        for effect in Effect::ALL {
            assert_eq!(Effect::from_name(effect.name()), Some(effect));
            for control in Control::ALL {
                let set = effect.standard().controls[control as usize] != 0;
                assert!(!set || effect.controls().contains(&control), "{effect:?} {control:?}");
            }
        }
    }

    #[test]
    fn lines_need_room() {
        let lines = |height| Effect::Tube.standard().values((384, 272), (1280, height))[5];
        assert!(lines(720) == 0.8 && lines(480) < 0.5 && lines(272) == 0.0);
    }
}
