# Phase 4: independent 4Faam6 test reference

`crates/fourfaam-dice-engine/tests/support/fourfaam6_reference.rs` is a
plain-Rust, test-side oracle for the 4Faam6 roll semantics. It imports no
`fourfaam-dice-engine` crate APIs, profile types, probability code, or runtime
resolver. The integration test in `tests/fourfaam6_reference.rs` exercises the
oracle itself against the normative exact-enumeration tables and representative
rule cases. A later adapter conformance test can import the same source by path
without making this helper depend on production code:

```rust
#[path = "support/fourfaam6_reference.rs"]
mod fourfaam6_reference;

let expected = fourfaam6_reference::resolve(
    [4, 3, 2, 3], // Gold, White, Black, Red
    14,
    &[1, -1],     // ordinary additive modifiers
    &[2, -1],     // eligible advantage/disadvantage sources
    &[1],         // independent tier-shift sources
    true,         // natural criticals enabled
    Some((-1, 3)),
);
assert_eq!(expected.initial_tier, 7);
```

## Value contract

`resolve([u8; 4], i32, &[i32], &[i32], &[i32], bool, Option<(i32, i32)>)`
returns a copyable `ReferenceResult`. Inputs are ordered G/W/B/R; faces must
be 1–6. The optional shift range is an inclusive `(minimum, maximum)` that
must contain zero. The test fixtures use modest signed source lists. The
helper sums ordinary modifiers, advantage sources, and independent shifts
before making the relevant decisions.

The result retains the raw faces and TD; the supplied modifier, advantage,
independent-shift slices and optional cap; raw total, modifier totals, and
uncapped/clamped advantage values; matching face; natural-critical policy and
event; orientation; initial tier; independent/combined/limited/applied shift
facts; final tier and zero-based tier index; effective critical-tier flag; and
final success. Orientation is `Some(0)` Gold, `Some(1)` White, or `Some(2)`
Black; natural critical outcomes have no orientation. Tiers are one-based.
`natural_critical` is encoded as `-1` for natural critical failure, `0` for no
event (including when disabled), and `+1` for natural critical success.
`advantage_state` is the five-state clamped signed level `-2..=2`. The applied
shift is the final tier minus the initial tier after the final 1–8 clamp.

Natural critical face multiplicities are counted explicitly. Ordinary outcome
selection uses a direct G/W/B-to-tier ordinal table; it does not calculate
probabilities or call an engine implementation. Red only selects tie priority.

## Checked fixtures

The integration test enumerates every one of the 1,296 ordered face tuples for
standard baselines and the published advantage-state rows. It checks:

- The natural-critical-enabled TD 14 tier counts
  `[63, 181, 172, 163, 218, 218, 218, 63]`, 63 critical failures and
  successes each, matching-face multiplicities of 21 per face, and the
  published non-critical orientation counts `[381, 390, 399]` (G/W/B).
- The natural-critical-disabled TD 14 baseline and every published advantage
  row for both natural-critical policies.
- TD 12/14/16 and equivalent additive-modifier cases, excess advantage-source
  cancellation, unrestricted tier shifts, and inclusive asymmetric shift
  limits across all tuples.
- The §17.6 representative modifier, tie-breaking, matching-face,
  natural-critical, shift cancellation, cap-before-final-tier-clamp, and
  effective-versus-natural critical distinctions. Additional assertions cover
  two-pair non-critical rolls, critical precedence over an otherwise-successful
  modified total, and all G/W/B ordinal tiers, including failures and successes.

The normative tables and representative inputs are specified in
`4Faam6-Dice-System-v0.1.0.md` §§2–3, 5–7 and
`fourfaam-dice-engine-technical-spec-v3.md` §§17.3, 17.5–17.6. This helper is
only an expected-value source for tests; it does not add a production profile,
resolver, numerical table, scaling path, or probability API.
