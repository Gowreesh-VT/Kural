//! Joins Windows' small packets of sound into parts of 100 ms, with the right times.

const PER_MS: f64 = 16.0;
const PART: usize = 1600;
/// Windows' own times may be wrong. Then the time at which the packet was read is used, unless it
/// follows the last packet about as closely as expected.
const NEAR_MS: f64 = 200.0;
const POSSIBLE_MS: f64 = 5000.0;

#[derive(Default)]
pub struct Packets {
    audio: Vec<i16>,
    /// When the last sample in `audio` was captured.
    end_ms: Option<f64>,
}

impl Packets {
    /// `start_ms` is when Windows says the packet began. `give` gets each finished part.
    pub fn add(
        &mut self,
        audio: &[i16],
        start_ms: Option<f64>,
        now_ms: f64,
        mut give: impl FnMut(f64, Vec<i16>),
    ) {
        let length = audio.len() as f64 / PER_MS;
        let next = self.end_ms.map(|end| end + length);
        let end = start_ms
            .filter(|start| (now_ms - start).abs() < POSSIBLE_MS)
            .map(|start| start + length)
            .or(next.filter(|next| (now_ms - next).abs() < NEAR_MS))
            .unwrap_or(now_ms);
        // Sound from both sides of a break never shares a part.
        if next.is_some_and(|next| (end - next).abs() > 5.0) {
            self.flush(&mut give);
        }
        self.audio.extend(audio);
        self.end_ms = Some(end);
        if self.audio.len() >= PART {
            self.flush(give);
        }
    }

    pub fn flush(&mut self, mut give: impl FnMut(f64, Vec<i16>)) {
        if let (Some(end), false) = (self.end_ms, self.audio.is_empty()) {
            give(end, std::mem::take(&mut self.audio));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEN_MS: [i16; 160] = [1; 160];

    fn run(packets: &[(Option<f64>, f64)]) -> Vec<(f64, usize)> {
        let (mut joined, mut parts) = (Packets::default(), vec![]);
        for &(start, now) in packets {
            joined.add(&TEN_MS, start, now, |end, audio| {
                parts.push((end, audio.len()))
            });
        }
        joined.flush(|end, audio| parts.push((end, audio.len())));
        parts
    }

    #[test]
    fn joins_small_packets() {
        let packets: Vec<_> = (0..25)
            .map(|i| f64::from(i) * 10.0)
            .map(|t| (Some(1000.0 + t), 1015.0 + t))
            .collect();
        assert_eq!(
            run(&packets),
            [(1100.0, 1600), (1200.0, 1600), (1250.0, 800)]
        );
    }

    #[test]
    fn a_break_ends_the_part() {
        let parts = run(&[
            (Some(0.0), 12.0),
            (Some(10.0), 22.0),
            (Some(4000.0), 4012.0),
        ]);
        assert_eq!(parts, [(20.0, 320), (4010.0, 160)]);
    }

    #[test]
    fn wrong_times_from_windows_are_not_used() {
        // None at all, then one from another clock: the packets still follow each other.
        let parts = run(&[(None, 500.0), (None, 530.0), (Some(9e9), 521.0)]);
        assert_eq!(parts, [(520.0, 480)]);
        // After a real break, the time of reading counts.
        assert_eq!(run(&[(None, 500.0), (None, 2000.0)]).len(), 2);
    }
}
