# Phase 1 — unbiased sampling and universal dice

This note freezes the first dice-sampling contract (`version::DICE_SAMPLING_VERSION == 1`) and describes the core dice/random APIs. The sampler is provider-independent: it consumes only `RawU64Rng::next_raw_u64` words, and every such call is made through one operation's shared `Budget`.

## Version-1 bounded mapping

The public primitive is:

```rust
pub fn sampling::sample_below<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    upper_exclusive: u128,
    budget: &mut Budget,
) -> Result<u128, Error>;
```

Its valid bound is `1..=2^64`. Define `W = 2^64`. For each candidate raw word `x`:

1. Charge one work unit, then request one raw `u64` through `Budget::next_raw_u64`.
2. Compute `p = u128(x) * upper_exclusive`, `lo = p mod W`, and `hi = floor(p / W)`.
3. Set `threshold = W mod upper_exclusive`. Reject the candidate when `lo < threshold`, and repeat steps 1–3. Otherwise return `hi`.

Every multiplication and sum that could fail in Rust is checked. `u128` represents the full product because `x < W` and `upper_exclusive <= W`. This multiply-high/rejection mapping is uniform over `[0, upper_exclusive)`; it does not use modulo reduction of the raw word. The raw candidate order, rejection test, returned high word, and all later decisions are version 1 behavior. Rejections consume raw-call and work budget, but never start another logical draw.

A bound of `2^64` returns the raw word unchanged: `threshold` is zero and `hi == x`. A bound of one returns zero with one logical draw but no raw word or work unit. Invalid bounds (zero or greater than `2^64`) fail before any counter or provider state changes. Raw/work/draw limits are checked before their respective work or provider call; failed increments are not charged. Provider state and successful earlier counters are not rolled back after a runtime failure.

## Draw, work, and zero-RNG rules

One logical draw means one requested outcome; raw candidates are a separate count. All samplers below use their caller's single `Budget`, including every rejection.

- One standard die, each numeric custom die, each weighted die, each inclusive range, each chance, and each uniform choice begins one logical draw.
- Standard `d1` has one logical draw per die and no raw calls. `roll_dice` rejects a zero count.
- `sample_below(1)`, a singleton signed/unsigned range, a 0/1 exact chance, a one-entry uniform choice, and a one-entry weighted face list begin their operation's logical draw(s) but consume no raw words. Endpoint chances still count one logical draw.
- Empty/singleton shuffles are no-ops and begin no logical draws.
- A shuffle of length `n >= 2` performs `n-1` logical draws, from the last position down to index 1. Its choice bound at position `i` is `i+1` and therefore every shuffle decision needs at least one raw word.

Work units are deterministic accounting units, not elapsed time. Each nondegenerate raw candidate charges one work unit before its raw-call attempt. Numeric custom-face rolls additionally charge the face-list length once before their static min/max bound scan; each die then uses constant-time indexing. Weighted selection charges one unit per declared face entry for its ordered ticket-to-face scan (except a single-entry list), in addition to candidate units. Constructor-time validation is RNG-free and bounded by `max_face_list_len`; it has no operation `Budget` to charge. Shuffle choices are charged through their sample candidates. Static lower bounds on draws and work are preflighted before RNG access; extra rejection work is checked as it occurs.

Bulk standard/custom/weighted rolls prevalidate positive count, face/sides bounds, full logical-draw and minimum-work requirements, and their statically knowable minimum raw-call requirements before allocating traces or consuming RNG. They also validate result length conversion and checked result-total bounds before the first raw call. A sample with bound greater than one needs at least one raw word; bound-one cases need none. Custom face lists and weighted definitions are validated before sampling, and one-entry weighted rolls need no raw words regardless of their weight. Shuffle preflights its known draw/work bounds and its `n-1` minimum raw calls before its first swap. Allocations use `try_reserve_exact` and return `Error::AllocationFailed`; there are no unchecked result allocations in the sampler.

A statically insufficient raw-call limit is rejected by nonmutating preflight: the provider, operation counters, allocated traces and (for shuffle) input slice remain unchanged. Preflights include raw calls already spent in the caller-owned `Budget`. They cover only the minimum requirement; rejection sampling may need additional candidates at runtime. Runtime errors (for example raw-call/work exhaustion after one or more accepted dice or a rejected candidate) do not roll back provider state or prior budget usage. Shuffle is in-place: swaps already completed in descending Fisher–Yates order remain if a later decision fails; the current step is not swapped until its sample succeeds. These partial-advancement semantics apply equally to the explicit-RNG API and `DiceEngine`.

## Public APIs

All functional operations have default-limit entry points and explicit-limit variants in `dice` or `random`. Their `_with_budget` forms accept a caller-owned `Budget` to share counters across calls in one operation. `DiceEngine<R: RawU64Rng>` owns the provider and has per-operation `Limits`; its methods delegate to the same functional implementations. No RNG is global or created implicitly.

Key signatures include:

```rust
pub fn dice::roll_die_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R, sides: u64, limits: Limits,
) -> Result<NumericRoll, Error>;
pub fn dice::roll_dice_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R, count: u64, sides: u64, budget: &mut Budget,
) -> Result<NumericRoll, Error>;
pub fn dice::roll_numeric_faces_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R, count: u64, faces: &NumericFaces, limits: Limits,
) -> Result<NumericFacesRoll, Error>;
pub fn random::range_inclusive<R: RawU64Rng + ?Sized>(
    rng: &mut R, start: i64, end: i64,
) -> Result<i64, Error>;
pub fn random::range_u64_inclusive<R: RawU64Rng + ?Sized>(
    rng: &mut R, start: u64, end: u64,
) -> Result<u64, Error>;
pub fn random::chance<R: RawU64Rng + ?Sized>(
    rng: &mut R, numerator: u64, denominator: u64,
) -> Result<bool, Error>;
pub fn random::choose_index<R: RawU64Rng + ?Sized, T>(
    rng: &mut R, values: &[T],
) -> Result<usize, Error>;
pub fn random::shuffle<R: RawU64Rng + ?Sized, T>(
    rng: &mut R, values: &mut [T],
) -> Result<(), Error>;
pub struct DiceEngine<R> { /* provider and limits */ }
```

Inclusive ranges reject `start > end`. Their width is computed in a wider checked type, so the complete signed `i64::MIN..=i64::MAX` and unsigned `0..=u64::MAX` intervals have width `2^64` without overflow. Chance is exact: it validates `denominator > 0` and `numerator <= denominator`, samples a ticket uniformly below the denominator, and succeeds iff ticket `< numerator`; no floating-point conversion is used. Empty choices are invalid. Fisher–Yates is in-place with deterministic descending index order.

`NumericRoll` exposes every positive `u64` face and a checked exact `u128` total. `NumericFaces` retains an ordered nonempty `Vec<i64>` including duplicates; its `NumericFacesRoll` exposes selected positions, individual signed results, and a checked `i128` total. These total types cover every `u64` dice count of the corresponding face domain. `WeightedFace<T>` / `WeightedFaces<T>` accept any payload, require every weight to be positive, preserve list order, and check the `u64` total weight. `WeightedRoll` stores stable positions with `face_at`; `total_i64` and `total_u64` are opt-in checked totals for lists with those exact payload types. Symbolic payloads require no numeric trait, conversion, or clone.

## Runtime mapping details for composite utilities

- Inclusive ranges compute their width, sample one zero-based offset with the shared primitive, then add it to the lower bound in checked `i128`/`u128` arithmetic.
- Exact chances sample a denominator-sized ticket as above. Endpoints (`0/denominator`, `denominator/denominator`) do not request raw words.
- Uniform choice samples a list position, so duplicate values remain separate equally likely entries.
- Weighted choice samples a ticket below the checked total weight, then selects the first ordered face whose cumulative inclusive weight endpoint exceeds the ticket. All rejection words and the face scan share the same budget.
- Fisher–Yates visits `i = n-1, n-2, ..., 1`; it samples `j` from `[0, i]` and swaps positions `i` and `j`. It performs no auxiliary allocation.

Static invalid input and knowable draw/work/allocation bounds are rejected before RNG access wherever the API can determine them. A raw provider may still exhaust a runtime raw/work limit during rejection; completed earlier dice/decisions stay consumed. No operation silently truncates results, changes a bound, or falls back to another sampler.
