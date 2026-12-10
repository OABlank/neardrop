use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::util::{ct_eq, random_bytes};

const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    BadCode,
    Expired,
    Used,
    RateLimited,
}

struct State {
    /// Normalized code, no dash.
    code: String,
    display: String,
    expires: Instant,
    failures: Vec<Instant>,
    used: bool,
    locked_until: Option<Instant>,
}

pub struct Pairing {
    inner: Mutex<State>,
}

impl Pairing {
    pub fn new() -> Self {
        let (display, code) = make_code();
        Self {
            inner: Mutex::new(State {
                code,
                display,
                expires: Instant::now() + Duration::from_secs(10 * 60),
                failures: Vec::new(),
                used: false,
                locked_until: None,
            }),
        }
    }

    pub fn current(&self) -> (String, Duration) {
        let g = self.inner.lock();
        let left = g.expires.saturating_duration_since(Instant::now());
        (g.display.clone(), left)
    }

    pub fn issue(&self) -> String {
        self.issue_for(Duration::from_secs(10 * 60))
    }

    pub fn issue_for(&self, ttl: Duration) -> String {
        let (display, code) = make_code();
        let mut g = self.inner.lock();
        g.code = code;
        g.display = display.clone();
        g.expires = Instant::now() + ttl;
        g.failures.clear();
        g.used = false;
        g.locked_until = None;
        display
    }

    pub fn verify(&self, presented: &str) -> Result<(), PairError> {
        let mut g = self.inner.lock();
        let now = Instant::now();
        if let Some(until) = g.locked_until {
            if now < until {
                return Err(PairError::RateLimited);
            }
            g.locked_until = None;
        }
        if now >= g.expires {
            return Err(PairError::Expired);
        }
        if g.used {
            return Err(PairError::Used);
        }
        let normalized = normalize(presented);
        if normalized.len() != g.code.len() || !ct_eq(normalized.as_bytes(), g.code.as_bytes()) {
            g.failures
                .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            g.failures.push(now);
            if g.failures.len() >= 5 {
                g.locked_until = Some(now + Duration::from_secs(60));
                g.failures.clear();
                return Err(PairError::RateLimited);
            }
            return Err(PairError::BadCode);
        }
        g.used = true;
        Ok(())
    }
}

impl Default for Pairing {
    fn default() -> Self {
        Self::new()
    }
}

pub fn normalize(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(|c| c.to_uppercase())
        .collect()
}

fn make_code() -> (String, String) {
    let bytes = random_bytes(8);
    let mut raw = String::with_capacity(8);
    for b in bytes {
        raw.push(ALPHABET[(b as usize) % ALPHABET.len()] as char);
    }
    let display = format!("{}-{}", &raw[..4], &raw[4..]);
    (display, raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_dashed_code_once() {
        let p = Pairing::new();
        let (display, _) = p.current();
        assert!(p.verify(&display).is_ok());
        assert_eq!(p.verify(&display), Err(PairError::Used));
    }

    #[test]
    fn rejects_wrong_and_rate_limits() {
        let p = Pairing::new();
        for _ in 0..4 {
            assert_eq!(p.verify("AAAAAAAA"), Err(PairError::BadCode));
        }
        assert_eq!(p.verify("BBBBBBBB"), Err(PairError::RateLimited));
    }

    #[test]
    fn expires() {
        let p = Pairing::new();
        let (display, _) = p.current();
        p.issue_for(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(20));
        // The newly issued code is the one that expires; the old display is simply wrong.
        let (fresh, _) = p.current();
        assert_ne!(fresh, display);
        std::thread::sleep(Duration::from_millis(30));
        // Re-issue with a tiny ttl via the stored expiry by waiting past issue_for.
        p.issue_for(Duration::from_millis(1));
        let (code, _) = p.current();
        std::thread::sleep(Duration::from_millis(15));
        assert_eq!(p.verify(&code), Err(PairError::Expired));
    }

    #[test]
    fn normalize_strips_dash_and_case() {
        assert_eq!(normalize(" abcd-efgh "), "ABCDEFGH");
    }
}
