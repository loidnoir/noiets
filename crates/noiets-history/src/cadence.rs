use std::time::Duration;

const SAMPLE_COUNT: usize = 7;
const WARMUP_SAMPLES: usize = 3;
const DEFAULT_WINDOW: Duration = Duration::from_millis(500);
const MIN_WINDOW: Duration = Duration::from_millis(180);
const MAX_WINDOW: Duration = Duration::from_millis(900);

#[derive(Default)]
pub(crate) struct Cadence {
    last: Option<Duration>,
    samples: [Duration; SAMPLE_COUNT],
    len: usize,
    next: usize,
}

impl Cadence {
    pub(crate) fn break_group(&mut self) {
        self.last = None;
    }

    pub(crate) fn advance(&mut self, elapsed: Duration) -> bool {
        let Some(interval) = self
            .last
            .replace(elapsed)
            .and_then(|last| elapsed.checked_sub(last))
        else {
            return false;
        };
        let merge = interval <= self.window();
        if !interval.is_zero() && (merge || (self.len < WARMUP_SAMPLES && interval <= MAX_WINDOW)) {
            self.samples[self.next] = interval;
            self.next = (self.next + 1) % SAMPLE_COUNT;
            self.len = (self.len + 1).min(SAMPLE_COUNT);
        }
        merge
    }

    fn window(&self) -> Duration {
        if self.len < WARMUP_SAMPLES {
            return DEFAULT_WINDOW;
        }
        let mut samples = self.samples;
        let samples = &mut samples[..self.len];
        samples.sort_unstable();
        let middle = samples.len() / 2;
        let median = (samples[(samples.len() - 1) / 2] + samples[middle]) / 2;
        (median * 3).clamp(MIN_WINDOW, MAX_WINDOW)
    }
}
