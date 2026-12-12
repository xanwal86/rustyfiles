//! The speed of the connection: the bytes a second that went in and out through one network adapter, from the counters Windows keeps
//! for it (`GetIfTable2`). Reading only; the island's speed button (`right.rs`) asks once a second while it is shown.
//!
//! The adapter is the one the connection is on (`network::NetworkSnapshot::adapter`), so the traffic of a VPN, of WSL or of a virtual
//! switch is not counted a second time.
use std::time::Instant;

use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::core::GUID;

/// Bytes a second: coming in (`down`) and going out (`up`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speed {
    pub down: u64,
    pub up: u64,
}

/// The bytes received and sent so far by the adapter with this GUID, or `None` when Windows has no such adapter.
pub fn octets(adapter: &GUID) -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: Windows fills `table` (and leaves it null when the call fails); the rows are copied out before the table is freed
    unsafe {
        let _ = GetIfTable2(&mut table);
        if table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let found = rows.iter().find(|r| r.InterfaceGuid == *adapter).map(|r| (r.InOctets, r.OutOctets));
        FreeMibTable(table as *const _);
        found
    }
}

/// Turns two readings of the counters into a speed.
#[derive(Default)]
pub struct Sampler {
    last: Option<(Instant, u64, u64)>,
}

impl Sampler {
    /// Forget the last reading (the adapter changed, or nothing could be read): the next one only starts the count.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// A reading of the counters at `at`. The speed since the one before, or `None` for the first (and for one that came too soon).
    pub fn push(&mut self, at: Instant, received: u64, sent: u64) -> Option<Speed> {
        let Some(prev) = self.last else {
            self.last = Some((at, received, sent));
            return None;
        };
        let secs = at.saturating_duration_since(prev.0).as_secs_f64();
        if secs < 0.2 {
            return None;
        }
        self.last = Some((at, received, sent));
        // (the counters start again when an adapter is switched off and on: a smaller number is a new start, not a negative speed)
        let rate = |now: u64, before: u64| if now >= before { ((now - before) as f64 / secs) as u64 } else { 0 };
        Some(Speed { down: rate(received, prev.1), up: rate(sent, prev.2) })
    }
}

/// The speed in at most four characters, for the button: "0K", "812K", "1.2M", "45M", "1.1G" (thousands, as the speeds of an
/// internet plan are counted).
pub fn short(bytes_per_s: u64) -> String {
    let (n, unit) = scaled(bytes_per_s);
    if unit != 'K' && (n * 10.0).round() < 100.0 { format!("{n:.1}{unit}") } else { format!("{n:.0}{unit}") }
}

/// The speed for the tip: "812 KB", "1.2 MB" (the caller adds "/s").
pub fn long(bytes_per_s: u64) -> String {
    let (n, unit) = scaled(bytes_per_s);
    if unit != 'K' && (n * 10.0).round() < 100.0 { format!("{n:.1} {unit}B") } else { format!("{n:.0} {unit}B") }
}

/// The number and the letter (K, M, G) with the number under a thousand once rounded.
fn scaled(bytes_per_s: u64) -> (f64, char) {
    let mut n = bytes_per_s as f64 / 1000.0;
    let mut unit = 'K';
    for next in ['M', 'G'] {
        if n.round() < 1000.0 {
            break;
        }
        n /= 1000.0;
        unit = next;
    }
    (n, unit)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_short_text_never_passes_four_characters() {
        for (bytes, want) in [(0, "0K"), (812_000, "812K"), (999_600, "1.0M"), (1_200_000, "1.2M"), (45_000_000, "45M"), (12_345_678_901, "12G")] {
            assert_eq!(short(bytes), want);
        }
        assert_eq!(long(1_200_000), "1.2 MB");
        assert_eq!(long(340_000), "340 KB");
    }

    #[test]
    fn a_speed_needs_two_readings_and_a_counter_that_starts_again_is_zero() {
        let (mut sampler, t0) = (Sampler::default(), Instant::now());
        assert_eq!(sampler.push(t0, 1000, 500), None);
        assert_eq!(sampler.push(t0 + Duration::from_secs(1), 3000, 700), Some(Speed { down: 2000, up: 200 }));
        assert_eq!(sampler.push(t0 + Duration::from_secs(2), 10, 10), Some(Speed { down: 0, up: 0 }));
        sampler.reset();
        assert_eq!(sampler.push(t0 + Duration::from_secs(3), 50, 50), None, "after a reset the next reading only starts the count");
    }
}
