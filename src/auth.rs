//! Password hashing, session tokens, and login/password-change rate limiting.
//!
//! * Server password: Argon2id stored as a PHC string in `account.sqlite`.
//!   Salt uses 128 bits of OS CSPRNG entropy via `getrandom`.
//! * Session token: random UUID v4 stored in `sessions`.
//! * Rate limiting: 5 attempts per key per 15 minutes (matching upstream's
//!   `express-rate-limit` window), atomically reserved before Argon2 runs so
//!   concurrent request bursts cannot bypass the limit.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_FAILED_ATTEMPTS: u32 = 5;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Cap tracked keys so changing client IPs cannot grow the map unboundedly.
const MAX_TRACKED_KEYS: usize = 1024;

pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).map_err(|e| format!("os rng failed: {e}"))?;
    let salt = SaltString::encode_b64(&salt_bytes)
        .map_err(|e| format!("salt encode failed: {e}"))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("argon2 hash failed: {e}"))
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Match upstream Actual's `isValidPassword`: any non-empty password is valid.
pub fn is_valid_password(password: &str) -> bool {
    !password.is_empty()
}

pub fn new_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Default)]
pub struct RateLimiter {
    inner: Mutex<HashMap<String, (u32, Instant)>>,
}

impl RateLimiter {
    /// Atomically check and reserve one attempt slot BEFORE running Argon2 so
    /// concurrent bursts cannot bypass the 5-attempt window. Call
    /// `record_success` on a valid password, or `release_attempt` if an
    /// internal error occurs before password verification.
    pub fn try_acquire(&self, key: &str) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((count, started)) = map.get_mut(key) {
            if started.elapsed() >= RATE_LIMIT_WINDOW {
                *count = 1;
                *started = Instant::now();
                return true;
            }
            if *count >= MAX_FAILED_ATTEMPTS {
                return false;
            }
            *count += 1;
            return true;
        }
        if map.len() >= MAX_TRACKED_KEYS {
            map.retain(|_, (_, started)| started.elapsed() < RATE_LIMIT_WINDOW);
            if map.len() >= MAX_TRACKED_KEYS {
                if let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (_, started))| *started)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
        }
        map.insert(key.to_string(), (1, Instant::now()));
        true
    }

    /// Release one reserved attempt slot if a request failed for a non-auth
    /// reason (e.g. `password-not-set` or DB/internal error).
    pub fn release_attempt(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((count, _)) = map.get_mut(key) {
            if *count <= 1 {
                map.remove(key);
            } else {
                *count -= 1;
            }
        }
    }

    pub fn record_success(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(key);
    }

    #[cfg(test)]
    fn tracked_len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(verify_password(&hash, "correct horse battery staple"));
        assert!(!verify_password(&hash, "wrong password"));
        assert!(!verify_password("not-a-hash", "whatever"));
        assert_ne!(hash, "correct horse battery staple");
    }

    #[test]
    fn password_non_empty_rule_matches_upstream() {
        assert!(!is_valid_password(""));
        assert!(is_valid_password("a"));
        assert!(is_valid_password("hunter2"));
        assert!(is_valid_password("12345678"));
    }

    #[test]
    fn rate_limiter_blocks_after_five_attempts() {
        let limiter = RateLimiter::default();
        for _ in 0..5 {
            assert!(limiter.try_acquire("1.2.3.4"));
        }
        assert!(!limiter.try_acquire("1.2.3.4"));
        // A different IP is unaffected; a success resets the counter.
        assert!(limiter.try_acquire("5.6.7.8"));
        limiter.record_success("1.2.3.4");
        assert!(limiter.try_acquire("1.2.3.4"));
        // Releasing a non-auth failure frees the slot.
        limiter.release_attempt("1.2.3.4");
        for _ in 0..5 {
            assert!(limiter.try_acquire("1.2.3.4"));
        }
        assert!(!limiter.try_acquire("1.2.3.4"));
    }

    #[test]
    fn rate_limiter_bounds_tracked_keys() {
        let limiter = RateLimiter::default();
        for i in 0..(MAX_TRACKED_KEYS + 50) {
            limiter.try_acquire(&format!("10.0.{}.{}", i / 256, i % 256));
        }
        assert!(limiter.tracked_len() <= MAX_TRACKED_KEYS);
    }
}
