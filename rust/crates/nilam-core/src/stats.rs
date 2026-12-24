//! What the system and battery cards say about the numbers Windows gives.

use crate::text::round_to_i32;

/// Time spent since start-up, summed over the processors. As Windows counts it,
/// kernel time includes idle time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

impl CpuTimes {
    /// How busy the processors were since `earlier`, in percent.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "a few seconds of 100 ns steps")]
    pub fn percent_since(self, earlier: Self) -> i32 {
        let since = |now: u64, then: u64| now.saturating_sub(then) as f64;
        let total = since(self.kernel, earlier.kernel) + since(self.user, earlier.user);
        if total <= 0.0 {
            return 0;
        }
        let used = 100.0 * (total - since(self.idle, earlier.idle)) / total;
        round_to_i32(used.clamp(0.0, 100.0))
    }
}

/// `None` if Windows reported no memory at all.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "the original divides doubles too")]
pub fn ram_percent(total: u64, available: u64) -> Option<i32> {
    let used = total.saturating_sub(available) as f64;
    (total > 0).then(|| round_to_i32((used / total as f64 * 100.0).clamp(0.0, 100.0)))
}

#[must_use]
#[expect(clippy::cast_precision_loss, reason = "shown in whole gigabytes")]
pub fn gigabytes(bytes: u64) -> i32 {
    round_to_i32(bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

/// As the C# app has it, for the comparison with that.
#[must_use]
pub fn disk_text(free_bytes: u64) -> String {
    format!("{} GB FREE", gigabytes(free_bytes))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    /// `None` when Windows does not know.
    pub percent: Option<u8>,
    /// Mains power is connected. Not the same as charging: a full battery on
    /// mains is not.
    pub on_mains: bool,
    pub charging: bool,
}

impl Battery {
    /// What to say under the percentage.
    #[must_use]
    pub fn status(&self) -> &'static str {
        match self {
            Self { charging: true, .. } => "Charging",
            Self {
                on_mains: true,
                percent: Some(100..),
                ..
            } => "Fully charged",
            Self { on_mains: true, .. } => "Plugged in",
            _ => "On battery",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_use_is_the_share_that_was_not_idle() {
        let then = CpuTimes {
            idle: 1000,
            kernel: 1500,
            user: 500,
        };
        let now = CpuTimes {
            idle: 1600,
            kernel: 2300,
            user: 700,
        };
        assert_eq!(now.percent_since(then), 40);
        assert_eq!(then.percent_since(then), 0);
        // A counter that ran backwards must not come out as a wild number.
        assert_eq!(then.percent_since(now), 0);
    }

    #[test]
    fn memory_and_disk_read_as_whole_numbers() {
        assert_eq!(ram_percent(16_000, 4_000), Some(75));
        assert_eq!(ram_percent(0, 0), None);
        assert_eq!(
            disk_text(123 * 1024 * 1024 * 1024 + 600 * 1024 * 1024),
            "124 GB FREE"
        );
        assert_eq!(disk_text(0), "0 GB FREE");
    }

    #[test]
    fn a_full_battery_on_mains_is_not_charging() {
        let full = Battery {
            percent: Some(100),
            on_mains: true,
            charging: false,
        };
        assert_eq!(full.status(), "Fully charged");
        assert_eq!(
            Battery {
                percent: Some(99),
                ..full
            }
            .status(),
            "Plugged in"
        );
        assert_eq!(
            Battery {
                charging: true,
                ..full
            }
            .status(),
            "Charging"
        );
        assert_eq!(Battery::default().status(), "On battery");
    }
}
