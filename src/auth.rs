//! Password hashing and session tokens (M0, single user).
//!
//! * Server password: Argon2id, stored as a PHC string in
//!   `account.sqlite` (`auth` table). Never plaintext, never raw SHA.
//!   The official web client never sees the hash, auth is server-side
//!   only, so Argon2id is safe here even though upstream uses bcrypt.
//! * Session token: a random UUID v4, stored in the `sessions` table,
//!   sent by clients in the `X-Actual-Token` header.
//! * Login rate limiting: 5 failed attempts per IP per 15 minutes,
//!   matching upstream's `express-rate-limit` window (5 / 15 min).
//!   Successful logins reset the counter.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rand::rngs::OsRng;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const MIN_PASSWORD_LEN: usize = 8;
const MAX_FAILED_ATTEMPTS: u32 = 5;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Cap tracked keys so spoofed or changing client IPs cannot grow the
/// map unboundedly in memory.
const MAX_TRACKED_KEYS: usize = 1024;

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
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

/// Upstream's exact password rules were not verified from source;
/// M0 enforces only a minimum length. Documented in README.md.
pub fn is_valid_password(password: &str) -> bool {
    password.chars().count() >= MIN_PASSWORD_LEN
}

pub fn new_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Default)]
pub struct RateLimiter {
    inner: Mutex<HashMap<String, (u32, Instant)>>,
}

impl RateLimiter {
    /// Returns false (reject) once a key has failed too often in the
    /// current window. Call `record_failure` on a failed login and
    /// `record_success` on a good one.
    pub fn allow(&self, key: &str) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(key) {
            Some((count, started)) if *count >= MAX_FAILED_ATTEMPTS && started.elapsed() < RATE_LIMIT_WINDOW => {
                false
            }
            Some((_, started)) if started.elapsed() >= RATE_LIMIT_WINDOW => {
                map.remove(key);
                true
            }
            _ => true,
        }
    }

    pub fn record_failure(&self, key: &str) {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_TRACKED_KEYS && !map.contains_key(key) {
            map.retain(|_, (_, started)| started.elapsed() < RATE_LIMIT_WINDOW);
            if map.len() >= MAX_TRACKED_KEYS {
                // Still full of active entries: evict the oldest window.
                if let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (_, started))| *started)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
        }
        let entry = map.entry(key.to_string()).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= RATE_LIMIT_WINDOW {
            *entry = (1, Instant::now());
        } else {
            entry.0 += 1;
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
    fn password_length_rule() {
        assert!(!is_valid_password("short"));
        assert!(is_valid_password("12345678"));
    }

    #[test]
    fn rate_limiter_blocks_after_five_failures() {
        let limiter = RateLimiter::default();
        for _ in 0..5 {
            assert!(limiter.allow("1.2.3.4"));
            limiter.record_failure("1.2.3.4");
        }
        assert!(!limiter.allow("1.2.3.4"));
        // A different IP is unaffected; a success resets the counter.
        assert!(limiter.allow("5.6.7.8"));
        limiter.record_success("1.2.3.4");
        assert!(limiter.allow("1.2.3.4"));
    }

    #[test]
    fn rate_limiter_bounds_tracked_keys() {
        let limiter = RateLimiter::default();
        for i in 0..(MAX_TRACKED_KEYS + 50) {
            limiter.record_failure(&format!("10.0.{}.{}", i / 256, i % 256));
        }
        assert!(limiter.tracked_len() <= MAX_TRACKED_KEYS);
    }
}
