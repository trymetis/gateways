use jiff::SignedDuration;

pub const DEFAULT_FREE_ATTEMPTS: u32 = 10;
pub const DEFAULT_FIRST_WAIT: SignedDuration = SignedDuration::from_mins(1);
pub const DEFAULT_LONGEST_WAIT: SignedDuration = SignedDuration::from_hours(1);
pub const DEFAULT_LINK_LIFETIME: SignedDuration = SignedDuration::from_hours(24);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Throttle {
    pub free_attempts: u32,
    pub first_wait: SignedDuration,
    pub longest_wait: SignedDuration,
}

impl Default for Throttle {
    fn default() -> Self {
        Self {
            free_attempts: DEFAULT_FREE_ATTEMPTS,
            first_wait: DEFAULT_FIRST_WAIT,
            longest_wait: DEFAULT_LONGEST_WAIT,
        }
    }
}

impl Throttle {
    #[must_use]
    pub fn wait(&self, failures: u32) -> Option<SignedDuration> {
        let doublings = failures.checked_sub(self.free_attempts)?.checked_sub(1)?;
        let doubled = 2_i32
            .checked_pow(doublings)
            .and_then(|factor| self.first_wait.checked_mul(factor));
        Some(doubled.map_or(self.longest_wait, |wait| wait.min(self.longest_wait)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub throttle: Throttle,
    pub link_lifetime: SignedDuration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            throttle: Throttle::default(),
            link_lifetime: DEFAULT_LINK_LIFETIME,
        }
    }
}

#[cfg(test)]
mod tests;
