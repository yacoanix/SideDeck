//! One-time pairing codes with expiry and brute-force lockout.
//!
//! A code is six digits from a CSPRNG, valid for two minutes and for a single successful use.
//! Five wrong attempts invalidate the code and lock pairing for 30 seconds. Codes are never
//! logged. Time is passed in so the rules are testable without sleeping.

use super::{ct_eq, random_below};
use std::time::{Duration, Instant};

/// How long a freshly issued code stays valid.
pub const CODE_TTL: Duration = Duration::from_secs(120);
/// Wrong attempts allowed before the code is invalidated.
pub const MAX_FAILURES: u32 = 5;
/// Lockout applied after too many wrong attempts.
pub const LOCKOUT: Duration = Duration::from_secs(30);

/// Why a pairing attempt was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairError {
    /// Too many failures; retry after the given number of seconds.
    Locked { retry_after_secs: u64 },
    /// No active code, expired code or wrong code (deliberately indistinguishable).
    Invalid,
}

/// State machine of the active pairing code.
#[derive(Debug, Default)]
pub struct Pairing {
    code: Option<(String, Instant)>,
    failures: u32,
    locked_until: Option<Instant>,
}

impl Pairing {
    /// Issues a new code (replacing any previous one) and returns it with its lifetime.
    /// An active lockout is kept: asking for a new code never lifts it.
    pub fn new_code(&mut self, now: Instant) -> (String, Duration) {
        let code = format!("{:06}", random_below(1_000_000));
        self.code = Some((code.clone(), now + CODE_TTL));
        self.failures = 0;
        (code, CODE_TTL)
    }

    /// Checks a code supplied by a device. Success consumes the code.
    pub fn verify(&mut self, candidate: &str, now: Instant) -> Result<(), PairError> {
        if let Some(until) = self.locked_until {
            if now < until {
                return Err(PairError::Locked {
                    retry_after_secs: (until - now).as_secs() + 1,
                });
            }
            self.locked_until = None;
        }

        let valid = match &self.code {
            Some((code, expires)) if now < *expires => {
                // Always run the constant-time comparison for an active code.
                ct_eq(code.as_bytes(), candidate.as_bytes())
            }
            _ => false,
        };

        if valid {
            self.code = None;
            self.failures = 0;
            return Ok(());
        }

        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.code = None;
            self.failures = 0;
            self.locked_until = Some(now + LOCKOUT);
        }
        Err(PairError::Invalid)
    }

    /// Whether a non-expired code exists (for the status screen).
    pub fn has_active_code(&self, now: Instant) -> bool {
        matches!(&self.code, Some((_, expires)) if now < *expires)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_six_digits() {
        let mut p = Pairing::default();
        let (code, ttl) = p.new_code(Instant::now());
        assert_eq!(code.len(), 6);
        assert!(code.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(ttl, CODE_TTL);
    }

    #[test]
    fn correct_code_works_once() {
        let mut p = Pairing::default();
        let t0 = Instant::now();
        let (code, _) = p.new_code(t0);
        assert_eq!(p.verify(&code, t0), Ok(()));
        assert_eq!(p.verify(&code, t0), Err(PairError::Invalid));
    }

    #[test]
    fn code_expires_after_two_minutes() {
        let mut p = Pairing::default();
        let t0 = Instant::now();
        let (code, _) = p.new_code(t0);
        assert!(p.has_active_code(t0 + Duration::from_secs(119)));
        assert_eq!(
            p.verify(&code, t0 + Duration::from_secs(121)),
            Err(PairError::Invalid)
        );
        assert!(!p.has_active_code(t0 + Duration::from_secs(121)));
    }

    #[test]
    fn no_code_means_invalid() {
        let mut p = Pairing::default();
        assert_eq!(p.verify("000000", Instant::now()), Err(PairError::Invalid));
    }

    #[test]
    fn five_failures_invalidate_code_and_lock() {
        let mut p = Pairing::default();
        let t0 = Instant::now();
        let (code, _) = p.new_code(t0);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..MAX_FAILURES {
            assert_eq!(p.verify(wrong, t0), Err(PairError::Invalid));
        }
        // The right code no longer works: it was invalidated and pairing is locked.
        assert!(matches!(p.verify(&code, t0), Err(PairError::Locked { .. })));
        assert!(matches!(
            p.verify(&code, t0 + Duration::from_secs(29)),
            Err(PairError::Locked { .. })
        ));
        // After the lockout a fresh code is needed; the old one is gone.
        let later = t0 + Duration::from_secs(31);
        assert_eq!(p.verify(&code, later), Err(PairError::Invalid));
        let (fresh, _) = p.new_code(later);
        assert_eq!(p.verify(&fresh, later), Ok(()));
    }

    #[test]
    fn new_code_does_not_lift_lockout() {
        let mut p = Pairing::default();
        let t0 = Instant::now();
        let (code, _) = p.new_code(t0);
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..MAX_FAILURES {
            let _ = p.verify(wrong, t0);
        }
        let (fresh, _) = p.new_code(t0);
        assert!(matches!(
            p.verify(&fresh, t0),
            Err(PairError::Locked { .. })
        ));
    }

    #[test]
    fn new_code_replaces_previous() {
        let mut p = Pairing::default();
        let t0 = Instant::now();
        let (first, _) = p.new_code(t0);
        let (second, _) = p.new_code(t0);
        if first != second {
            assert_eq!(p.verify(&first, t0), Err(PairError::Invalid));
        }
        assert_eq!(p.verify(&second, t0), Ok(()));
    }
}
