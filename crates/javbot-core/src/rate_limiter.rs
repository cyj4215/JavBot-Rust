use parking_lot::Mutex;
use std::time::{Duration, Instant};

pub struct RateLimiter {
    min_interval: Duration,
    last_call: Mutex<Option<Instant>>,
}

impl RateLimiter {
    pub fn new(calls_per_second: f64) -> Self {
        let cps = if calls_per_second <= 0.0 {
            1.0
        } else {
            calls_per_second
        };
        Self {
            min_interval: Duration::from_secs_f64(1.0 / cps),
            last_call: Mutex::new(None),
        }
    }

    fn reserve(&self) -> Option<Duration> {
        let mut last = self.last_call.lock();
        let now = Instant::now();
        if let Some(prev) = *last {
            let elapsed = now.duration_since(prev);
            if elapsed < self.min_interval {
                return Some(self.min_interval - elapsed);
            }
        }
        *last = Some(now);
        None
    }

    pub fn wait(&self) {
        loop {
            match self.reserve() {
                None => return,
                Some(delay) => std::thread::sleep(delay),
            }
        }
    }

    pub async fn async_wait(&self) {
        loop {
            match self.reserve() {
                None => return,
                Some(delay) => tokio::time::sleep(delay).await,
            }
        }
    }
}
