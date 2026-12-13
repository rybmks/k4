use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

pub struct RandomGenerator {
    inner: StdRng,
}

impl RandomGenerator {
    pub fn new(seed: u64) -> Self {
        Self {
            inner: StdRng::seed_from_u64(seed),
        }
    }

    pub fn exponential(&mut self, rate_per_minute: f64) -> f64 {
        let uniform: f64 = self.inner.random();
        -(-uniform).ln_1p() / rate_per_minute
    }

    pub fn uniform_inclusive(&mut self, min: f64, max: f64) -> f64 {
        self.inner.random_range(min..=max)
    }
}
