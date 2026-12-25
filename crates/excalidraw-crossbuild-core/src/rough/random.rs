//! The PRNG roughjs uses: `Random` from `packages/math/src/random.ts`
//! (roughjs `src/math.ts`), plus a stand-in for `Math.random`.
//!
//! Ported from roughjs@4.6.4 (src/math.ts): https://github.com/pshihn/rough/blob/7944f1c/src/math.ts
//! MIT License, Copyright (c) 2019 Preet Shihn. See LICENSE.

use std::fmt;
use std::sync::{Arc, Mutex};

use super::jsmath::to_int32;

/// `Random` in `packages/math/src/random.ts`: a Park–Miller style LCG on
/// 32-bit integers (`Math.imul(48271, seed)`).
///
/// A seed of `0` (or `NaN`) makes every draw fall back to `Math.random()`,
/// as upstream does; here that is the options' [`MathRandom`].
#[derive(Clone, Debug, PartialEq)]
pub struct Random {
    /// The JS number held in `this.seed`: the constructor argument until the
    /// first draw, then an int32.
    seed: f64,
}

impl Random {
    pub fn new(seed: f64) -> Self {
        Random { seed }
    }

    /// `next()`.
    pub fn next(&mut self, math_random: &MathRandom) -> f64 {
        if self.seed != 0.0 && !self.seed.is_nan() {
            let s = 48271i32.wrapping_mul(to_int32(self.seed));
            self.seed = s as f64;
            return ((0x7fff_ffff & s) as f64) / 2_147_483_648.0;
        }
        math_random.next()
    }
}

type RandomFn = dyn FnMut() -> f64 + Send;

/// The `Math.random()` that roughjs falls back to: for the dots filler, for
/// a randomizer with seed 0, and for the hachure skip offset when no
/// randomizer exists yet. Excalidraw elements always have a non-zero seed,
/// so their shapes never reach it.
///
/// Clones share one sequence, like the one global `Math.random`.
///
/// DEVIATION: the default is a fixed-seed sequence rather than real
/// randomness, so output is deterministic; set your own with
/// [`MathRandom::new`] (the golden tests use one that replays the sequence
/// the JS side was given).
#[derive(Clone)]
pub struct MathRandom(Arc<Mutex<Box<RandomFn>>>);

impl MathRandom {
    /// `f` must return values in `[0, 1)`.
    pub fn new(f: impl FnMut() -> f64 + Send + 'static) -> Self {
        MathRandom(Arc::new(Mutex::new(Box::new(f))))
    }

    /// A `Random` LCG with the given (non-zero) seed.
    pub fn seeded(seed: i32) -> Self {
        let mut r = Random::new(seed as f64);
        let fallback = MathRandom::new(|| 0.5);
        MathRandom::new(move || r.next(&fallback))
    }

    pub fn next(&self) -> f64 {
        let mut f = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f()
    }
}

impl Default for MathRandom {
    fn default() -> Self {
        MathRandom::seeded(0x2545_F491)
    }
}

impl fmt::Debug for MathRandom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MathRandom")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcg_matches_js() {
        let m = MathRandom::new(|| panic!("seeded random must not fall back"));
        let mut r = Random::new(1.0);
        assert_eq!(r.next(&m), 48271.0 / 2f64.powi(31));
        let expected = ((48271i32.wrapping_mul(48271)) & 0x7fff_ffff) as f64 / 2f64.powi(31);
        assert_eq!(r.next(&m), expected);
    }

    #[test]
    fn seed_zero_falls_back() {
        let m = MathRandom::new(|| 0.25);
        let mut r = Random::new(0.0);
        assert_eq!(r.next(&m), 0.25);
    }
}
