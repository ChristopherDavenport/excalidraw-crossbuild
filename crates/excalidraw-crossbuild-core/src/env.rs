//! Sources of randomness and time.
//!
//! Every edit bumps `versionNonce` and `updated`, and new elements get a
//! random `id` and `seed`. All of that goes through [`Env`] so tests (and the
//! golden harness) can run deterministically, mirroring upstream's test mode
//! (`reseed`, `id0, id1, ...`, `updated = 1`).

/// Port of `Random` from `packages/math/src/random.ts` (roughjs's LCG).
///
/// With a non-zero seed the sequence is identical to the JS one, so a
/// deterministic run reproduces upstream's `randomInteger()` values.
#[derive(Clone, Debug)]
pub struct Random {
    seed: i32,
}

impl Random {
    pub fn new(seed: i64) -> Self {
        Self { seed: seed as i32 }
    }

    #[allow(clippy::should_implement_trait)] // keeps upstream's name
    /// A float in `[0, 1)`. Upstream falls back to `Math.random()` when the
    /// seed is 0; we substitute a fresh non-zero seed instead.
    pub fn next(&mut self) -> f64 {
        if self.seed == 0 {
            self.seed = (os_random_u64() as i32) | 1;
        }
        self.seed = self.seed.wrapping_mul(48271);
        ((self.seed & 0x7fff_ffff) as f64) / 2f64.powi(31)
    }

    /// `Math.floor(random.next() * 2 ** 31)`, as `randomInteger()` upstream.
    pub fn next_integer(&mut self) -> i64 {
        (self.next() * 2f64.powi(31)).floor() as i64
    }
}

/// Randomness and clock used by every operation that changes elements.
pub trait Env {
    /// Integer in `[0, 2^31)`, used for `seed` and `versionNonce`.
    fn random_integer(&mut self) -> i64;
    /// A fresh element/group id.
    fn random_id(&mut self) -> String;
    /// Value written to `updated` (epoch milliseconds).
    fn now_ms(&mut self) -> i64;
}

/// Production environment: wall clock and nanoid-style ids.
#[derive(Debug)]
pub struct SystemEnv {
    random: Random,
}

impl Default for SystemEnv {
    fn default() -> Self {
        Self {
            random: Random::new(((os_random_u64() as i32) | 1) as i64),
        }
    }
}

impl Env for SystemEnv {
    fn random_integer(&mut self) -> i64 {
        self.random.next_integer()
    }

    fn random_id(&mut self) -> String {
        // URL-safe alphabet and length, as nanoid uses.
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-";
        let mut id = String::with_capacity(21);
        let mut bits = 0u64;
        let mut avail = 0;
        for _ in 0..21 {
            if avail < 6 {
                bits = os_random_u64();
                avail = 64;
            }
            id.push(ALPHABET[(bits & 63) as usize] as char);
            bits >>= 6;
            avail -= 6;
        }
        id
    }

    fn now_ms(&mut self) -> i64 {
        platform::now_ms()
    }
}

/// Deterministic environment matching upstream's test mode: after
/// `reseed(seed)`, ids are `id0, id1, ...` and timestamps are a fixed value
/// (upstream uses `1`).
#[derive(Clone, Debug)]
pub struct DeterministicEnv {
    random: Random,
    next_id: u64,
    pub now: i64,
}

impl DeterministicEnv {
    pub fn new(seed: i64) -> Self {
        Self {
            random: Random::new(seed),
            next_id: 0,
            now: 1,
        }
    }
}

impl Env for DeterministicEnv {
    fn random_integer(&mut self) -> i64 {
        self.random.next_integer()
    }

    fn random_id(&mut self) -> String {
        let id = format!("id{}", self.next_id);
        self.next_id += 1;
        id
    }

    fn now_ms(&mut self) -> i64 {
        self.now
    }
}

use platform::os_random_u64;

/// The clock and entropy [`SystemEnv`] uses.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod platform {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    pub fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn os_random_u64() -> u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.finish()
    }
}

/// In a browser or Node.js (`wasm32-unknown-unknown`), where `std` has no
/// clock and no entropy: `Date.now()` and `crypto.getRandomValues`, which
/// upstream's `Date.now()` and nanoid use too.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod platform {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = crypto, js_name = getRandomValues)]
        fn get_random_values(buf: &mut [u8]);
    }

    pub fn now_ms() -> i64 {
        js_sys::Date::now() as i64
    }

    pub fn os_random_u64() -> u64 {
        let mut buf = [0u8; 8];
        get_random_values(&mut buf);
        u64::from_le_bytes(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcg_matches_js() {
        // new Random(1).next() in JS: imul(48271, 1) = 48271; 48271 / 2^31
        let mut r = Random::new(1);
        assert_eq!(r.next(), 48271.0 / 2f64.powi(31));
        // second: imul(48271, 48271) = 2330089441 -> wraps to -1964877855
        let expected = ((48271i32.wrapping_mul(48271)) & 0x7fff_ffff) as f64 / 2f64.powi(31);
        assert_eq!(r.next(), expected);
    }

    #[test]
    fn deterministic_ids() {
        let mut env = DeterministicEnv::new(42);
        assert_eq!(env.random_id(), "id0");
        assert_eq!(env.random_id(), "id1");
        assert_eq!(env.now_ms(), 1);
    }
}
