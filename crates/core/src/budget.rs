//! UEX call budget: at most `cap` requests per minute per installed copy, and a
//! growing pause after UEX answers `requests_limit_reached`. Pure logic with an
//! injected clock, so it is tested without sleeping.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
const FIRST_PAUSE: Duration = Duration::from_secs(60);
const MAX_PAUSE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug)]
pub struct CallBudget {
    cap: usize,
    recent: VecDeque<Instant>,
    paused_until: Option<Instant>,
    next_pause: Duration,
}

impl CallBudget {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            recent: VecDeque::new(),
            paused_until: None,
            next_pause: FIRST_PAUSE,
        }
    }

    /// Ok if a call may start now (and records it); otherwise how long to wait.
    pub fn try_start(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(until) = self.paused_until {
            if now < until {
                return Err(until - now);
            }
            self.paused_until = None;
        }
        while self
            .recent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            self.recent.pop_front();
        }
        if self.recent.len() >= self.cap {
            let oldest = self.recent[0];
            return Err(WINDOW - now.duration_since(oldest));
        }
        self.recent.push_back(now);
        Ok(())
    }

    /// UEX said `requests_limit_reached`: pause every call, longer each time in a row.
    pub fn rate_limited(&mut self, now: Instant) {
        self.paused_until = Some(now + self.next_pause);
        self.next_pause = (self.next_pause * 2).min(MAX_PAUSE);
    }

    /// A call went through: the next rate-limit pause starts short again.
    pub fn succeeded(&mut self) {
        self.next_pause = FIRST_PAUSE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_calls_per_minute() {
        let t0 = Instant::now();
        let mut b = CallBudget::new(10);
        for _ in 0..10 {
            assert!(b.try_start(t0).is_ok());
        }
        assert_eq!(
            b.try_start(t0 + Duration::from_secs(20)),
            Err(Duration::from_secs(40))
        );
        assert!(b.try_start(t0 + WINDOW).is_ok());
    }

    #[test]
    fn rate_limit_pause_grows_and_resets() {
        let t0 = Instant::now();
        let mut b = CallBudget::new(10);
        b.rate_limited(t0);
        assert_eq!(b.try_start(t0), Err(FIRST_PAUSE));
        let t1 = t0 + FIRST_PAUSE;
        assert!(b.try_start(t1).is_ok());
        b.rate_limited(t1);
        assert_eq!(b.try_start(t1), Err(FIRST_PAUSE * 2));
        b.succeeded();
        b.rate_limited(t1);
        assert_eq!(b.try_start(t1), Err(FIRST_PAUSE));
    }

    #[test]
    fn pause_never_exceeds_max() {
        let t0 = Instant::now();
        let mut b = CallBudget::new(10);
        for _ in 0..10 {
            b.rate_limited(t0);
        }
        assert_eq!(b.try_start(t0), Err(MAX_PAUSE));
    }
}
