//! Interface scale steps offered in Settings and by the zoom shortcuts.

/// Interface scale in percent, always one of [`UiScale::STEPS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UiScale(u16);

impl Default for UiScale {
    fn default() -> Self {
        Self(100)
    }
}

impl UiScale {
    /// Offered steps, smallest first.
    pub const STEPS: [Self; 5] = [Self(90), Self(100), Self(115), Self(125), Self(140)];

    /// Step closest to a stored value; a hand-edited config cannot make the
    /// window unusable.
    #[must_use]
    pub fn from_percent(percent: u16) -> Self {
        Self::STEPS
            .into_iter()
            .min_by_key(|step| step.0.abs_diff(percent))
            .unwrap_or_default()
    }

    /// Value in percent.
    #[must_use]
    pub const fn percent(self) -> u16 {
        self.0
    }

    /// Multiplier applied to layout sizes.
    #[must_use]
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// Next larger step, or the largest one.
    #[must_use]
    pub fn larger(self) -> Self {
        Self::STEPS
            .into_iter()
            .find(|step| step.0 > self.0)
            .unwrap_or(self)
    }

    /// Next smaller step, or the smallest one.
    #[must_use]
    pub fn smaller(self) -> Self {
        Self::STEPS
            .into_iter()
            .rev()
            .find(|step| step.0 < self.0)
            .unwrap_or(self)
    }
}

#[cfg(test)]
mod tests {
    use super::UiScale;

    #[test]
    fn steps_walk_up_and_down_and_stop_at_the_ends() {
        let mut scale = UiScale::default();
        let mut seen = Vec::new();
        for _ in 0..5 {
            scale = scale.larger();
            seen.push(scale.percent());
        }
        assert_eq!(seen, [115, 125, 140, 140, 140]);
        seen.clear();
        for _ in 0..5 {
            scale = scale.smaller();
            seen.push(scale.percent());
        }
        assert_eq!(seen, [125, 115, 100, 90, 90]);
    }

    #[test]
    fn stored_values_snap_to_a_step() {
        for (raw, want) in [(0, 90), (100, 100), (118, 115), (130, 125), (9_000, 140)] {
            assert_eq!(UiScale::from_percent(raw).percent(), want, "{raw}");
        }
        assert!((UiScale::from_percent(125).factor() - 1.25).abs() < f32::EPSILON);
    }
}
