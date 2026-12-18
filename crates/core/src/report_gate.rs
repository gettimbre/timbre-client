//! Deduplication and rate limiting of automatic problem reports.

use std::collections::VecDeque;

/// The same problem is reported at most once in this window.
pub const SAME_REPORT_WINDOW_SECS: u64 = 6 * 3_600;
/// Window of the overall limit.
pub const REPORT_WINDOW_SECS: u64 = 3_600;
/// Reports sent within [`REPORT_WINDOW_SECS`] before the rest are held back.
pub const MAX_REPORTS_PER_WINDOW: usize = 5;
const MAX_REMEMBERED: usize = 64;

/// Remembers which reports were sent and when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportGate {
    sent: VecDeque<(u64, u64)>,
}

impl ReportGate {
    /// Claim a slot for the problem `fingerprint` at `now_secs`; `false` means
    /// the report must not be sent.
    pub fn admit(&mut self, fingerprint: u64, now_secs: u64) -> bool {
        // A clock set back would otherwise block reports until it catches up.
        self.sent
            .retain(|(_, at)| *at <= now_secs && now_secs - *at < SAME_REPORT_WINDOW_SECS);
        let recent = self
            .sent
            .iter()
            .filter(|(_, at)| now_secs - *at < REPORT_WINDOW_SECS)
            .count();
        if recent >= MAX_REPORTS_PER_WINDOW || self.sent.iter().any(|(fp, _)| *fp == fingerprint) {
            return false;
        }
        if self.sent.len() >= MAX_REMEMBERED {
            self.sent.pop_front();
        }
        self.sent.push_back((fingerprint, now_secs));
        true
    }

    /// Give a claimed slot back after the report could not be delivered.
    pub fn release(&mut self, fingerprint: u64) {
        self.sent.retain(|(fp, _)| *fp != fingerprint);
    }

    /// Text form kept on disk, so a crash loop stays limited across restarts.
    #[must_use]
    pub fn to_text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        for (fp, at) in &self.sent {
            let _ = writeln!(out, "{fp:016x} {at}");
        }
        out
    }

    /// Read [`Self::to_text`] output; unreadable lines are ignored.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let sent = text
            .lines()
            .filter_map(|line| {
                let (fp, at) = line.split_once(' ')?;
                Some((u64::from_str_radix(fp, 16).ok()?, at.trim().parse().ok()?))
            })
            .take(MAX_REMEMBERED)
            .collect();
        Self { sent }
    }
}

/// Stable FNV-1a hash of the parts that make two problems the same one.
#[must_use]
pub fn report_fingerprint(parts: &[&str]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for part in parts {
        for byte in part.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_problem_is_sent_once_per_window() {
        let mut gate = ReportGate::default();
        let fp = report_fingerprint(&["playback", "audio_dsp.decode_failed", "soundcloud"]);
        assert!(gate.admit(fp, 1_000));
        assert!(!gate.admit(fp, 1_001));
        assert!(gate.admit(fp, 1_000 + SAME_REPORT_WINDOW_SECS));
    }

    #[test]
    fn a_burst_of_different_problems_is_limited() {
        let mut gate = ReportGate::default();
        let sent = (0..20).filter(|n| gate.admit(*n, 50_000)).count();
        assert_eq!(sent, MAX_REPORTS_PER_WINDOW);
        assert!(gate.admit(99, 50_000 + REPORT_WINDOW_SECS));
    }

    #[test]
    fn failed_delivery_and_clock_changes_do_not_block_forever() {
        let mut gate = ReportGate::default();
        assert!(gate.admit(1, 9_000));
        gate.release(1);
        assert!(gate.admit(1, 9_000));
        assert!(gate.admit(1, 10));
    }

    #[test]
    fn the_text_form_round_trips_and_skips_garbage() {
        let mut gate = ReportGate::default();
        let _ = gate.admit(0xdead_beef, 100);
        assert_eq!(ReportGate::from_text(&gate.to_text()), gate);
        assert_eq!(
            ReportGate::from_text("zz\nnot a line\n"),
            ReportGate::default()
        );
    }

    #[test]
    fn fingerprints_keep_part_boundaries() {
        assert_ne!(
            report_fingerprint(&["ab", "c"]),
            report_fingerprint(&["a", "bc"])
        );
    }
}
