//! Test-only runtime parity harness for the default core on native and bare WASM.
//!
//! The WASM entry points expose a tiny read-only report ABI so the same Rust
//! scenario can be executed by Node without a wrapper, imported JavaScript
//! APIs, or mutable global state. The exported functions recompute a short
//! deterministic report for each read; this keeps the body safe and simple.

use std::fmt::Write as _;

use fourfaam_dice_engine::{
    Budget,
    dice::roll_dice_with_budget,
    rng::{ChaCha8Rng, RawU64Rng, Seed256},
    sampling::sample_below,
};

const SEED: u64 = 0x0123_4567_89ab_cdef;
const STREAM: u64 = 17;

struct ScriptedRng {
    words: [u64; 2],
    consumed: usize,
}

impl RawU64Rng for ScriptedRng {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words[self.consumed];
        self.consumed += 1;
        word
    }
}

fn scenario_report() -> Result<String, String> {
    let seed = Seed256::from_u64(SEED);
    let mut rng = ChaCha8Rng::with_stream(seed, STREAM);
    let first_raw = rng.next_raw_u64();

    let mut dice_budget = Budget::default();
    let d6 = roll_dice_with_budget(&mut rng, 4, 6, &mut dice_budget)
        .map_err(|error| error.to_string())?;
    let d20 = roll_dice_with_budget(&mut rng, 1, 20, &mut dice_budget)
        .map_err(|error| error.to_string())?;
    if d6.values().len() != 4 || !d6.values().iter().all(|value| (1..=6).contains(value)) {
        return Err("4d6 result was outside the expected shape or range".into());
    }
    if d20.values().len() != 1 || !d20.values().iter().all(|value| (1..=20).contains(value)) {
        return Err("d20 result was outside the expected shape or range".into());
    }

    let snapshot = rng.snapshot();
    let continuation = [rng.next_raw_u64(), rng.next_raw_u64()];
    let mut restored = ChaCha8Rng::restore(&snapshot).map_err(|error| error.to_string())?;
    let restored_continuation = [restored.next_raw_u64(), restored.next_raw_u64()];
    if continuation != restored_continuation {
        return Err("restored RNG did not continue the captured stream".into());
    }

    // For bound 3, raw 0 is rejected (2^64 mod 3 == 1); u64::MAX is
    // accepted and maps to 2. This deliberately exercises the rejection path.
    let mut scripted = ScriptedRng {
        words: [0, u64::MAX],
        consumed: 0,
    };
    let mut scripted_budget = Budget::default();
    let sampled =
        sample_below(&mut scripted, 3, &mut scripted_budget).map_err(|error| error.to_string())?;
    let scripted_usage = scripted_budget.usage();
    if sampled != 2
        || scripted.consumed != 2
        || scripted_usage.logical_draws != 1
        || scripted_usage.work_units != 2
        || scripted_usage.raw_rng_calls != 2
    {
        return Err(
            "scripted rejection did not consume the expected candidate and budget counts".into(),
        );
    }

    let mut seed_hex = String::with_capacity(64);
    for byte in seed.as_bytes() {
        write!(&mut seed_hex, "{byte:02x}").expect("writing to String is infallible");
    }

    let dice_usage = dice_budget.usage();
    Ok(format!(
        concat!(
            "phase-1-wasm-smoke-v1\n",
            "seed_u64={SEED}\n",
            "seed256={seed_hex}\n",
            "stream={STREAM}\n",
            "first_raw={first_raw:016x}\n",
            "dice_4d6={:?};total={}\n",
            "die_d20={:?};total={}\n",
            "dice_budget=draws:{},work:{},raw:{}\n",
            "snapshot_word_position={}\n",
            "continuation={:016x},{:016x}\n",
            "restored_continuation={:016x},{:016x}\n",
            "scripted_sample_below_3={};draws={};work={};raw={}\n",
            "result=PASS\n"
        ),
        d6.values(),
        d6.total(),
        d20.values(),
        d20.total(),
        dice_usage.logical_draws,
        dice_usage.work_units,
        dice_usage.raw_rng_calls,
        snapshot.word_position,
        continuation[0],
        continuation[1],
        restored_continuation[0],
        restored_continuation[1],
        sampled,
        scripted_usage.logical_draws,
        scripted_usage.work_units,
        scripted_usage.raw_rng_calls,
        SEED = SEED,
        seed_hex = seed_hex,
        STREAM = STREAM,
        first_raw = first_raw,
    ))
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let report = scenario_report().unwrap_or_else(|error| panic!("smoke scenario failed: {error}"));
    print!("{report}");
}

#[cfg(target_arch = "wasm32")]
fn main() {}

/// Return the byte length of the deterministic report, or zero on failure.
///
/// This is deliberately a minimal test ABI, not a production binding.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn phase1_wasm_smoke_report_len() -> u32 {
    scenario_report()
        .ok()
        .and_then(|report| u32::try_from(report.len()).ok())
        .unwrap_or(0)
}

/// Return one report byte, or `u32::MAX` for an invalid offset or failed run.
///
/// Recomputing a small deterministic report avoids a shared mutable output
/// buffer and keeps this test-only export's implementation safe Rust.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn phase1_wasm_smoke_report_byte(offset: u32) -> u32 {
    scenario_report()
        .ok()
        .and_then(|report| report.as_bytes().get(offset as usize).copied())
        .map(u32::from)
        .unwrap_or(u32::MAX)
}
