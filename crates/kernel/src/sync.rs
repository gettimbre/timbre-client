//! Keyset cursors for initial bootstrap and incremental delta sync.

/// Wire-compatible sync cursor matching Timbre's `/api/v1/sync` contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncCursor {
    /// Multi-page snapshot bootstrap over `(after_seq, snapshot_seq]`.
    Bootstrap {
        /// Highest live sequence already received.
        after_seq: u64,
        /// Snapshot ceiling anchored on page 1 (`0` before page 1).
        snapshot_seq: u64,
    },
    /// Incremental delta sync after `seq`.
    Delta(u64),
}

impl SyncCursor {
    /// Fresh initial bootstrap cursor (`"0"`).
    pub const START: Self = Self::Bootstrap {
        after_seq: 0,
        snapshot_seq: 0,
    };

    /// Encode this cursor to its wire representation accepted by `/api/v1/sync`.
    pub fn encode(self) -> String {
        match self {
            Self::Bootstrap {
                after_seq: 0,
                snapshot_seq: 0,
            }
            | Self::Delta(0) => "0".to_owned(),
            Self::Bootstrap {
                after_seq,
                snapshot_seq,
            } => format!("b:{after_seq}:{snapshot_seq}"),
            Self::Delta(seq) => seq.to_string(),
        }
    }

    /// Parse a wire cursor string produced by [`Self::encode`] or Timbre server.
    pub fn parse(raw: &str) -> Option<Self> {
        if raw == "0" {
            return Some(Self::START);
        }
        if let Some(rest) = raw.strip_prefix("b:") {
            let (after_str, snapshot_str) = rest.split_once(':')?;
            let after_seq = parse_ascii_u64(after_str)?;
            let snapshot_seq = parse_ascii_u64(snapshot_str)?;
            if snapshot_seq == 0 || after_seq > snapshot_seq {
                return None;
            }
            return Some(Self::Bootstrap {
                after_seq,
                snapshot_seq,
            });
        }
        let seq = parse_ascii_u64(raw)?;
        if seq == 0 {
            return None;
        }
        Some(Self::Delta(seq))
    }
}

fn parse_ascii_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::SyncCursor;

    #[test]
    fn roundtrips_valid_cursors_and_rejects_malformed_inputs() {
        assert_eq!(SyncCursor::START.encode(), "0");
        assert_eq!(SyncCursor::Delta(0).encode(), "0");
        assert_eq!(SyncCursor::parse("0"), Some(SyncCursor::START));

        let boot = SyncCursor::Bootstrap {
            after_seq: 42,
            snapshot_seq: 100,
        };
        assert_eq!(boot.encode(), "b:42:100");
        assert_eq!(SyncCursor::parse("b:42:100"), Some(boot));

        let delta = SyncCursor::Delta(u64::MAX);
        assert_eq!(SyncCursor::parse(&delta.encode()), Some(delta));

        for bad in [
            "",
            " ",
            "00",
            "+1",
            "-1",
            "1 ",
            " 1",
            "abc",
            "b:",
            "b:0:0",
            "b:5:0",
            "b:6:5",
            "b:+1:5",
            "b:1:5:9",
            "999999999999999999999999",
        ] {
            assert_eq!(SyncCursor::parse(bad), None, "must reject {bad:?}");
        }
    }
}
