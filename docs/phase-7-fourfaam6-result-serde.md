# 4Faam6 detailed-result Serde snapshot

`FourFaam6ResultSnapshot` is the optional, owned Serde representation of a detailed typed 4Faam6 resolution. It captures the result facts and supplied configuration, the standard-profile identity, and—when the result came from a roll—the original four raw values, FDN trace, and sampling counters. It is format-independent data, not a persistence, replay, or RNG-state service.

## Enable, capture, and round-trip

Enable the crate features `serde` and `expressions`. Applications choose a Serde codec; the engine does not prescribe JSON or provide storage. For example:

```rust,ignore
let result = standard_profile()?.roll(options, &mut rng)?;
let snapshot = FourFaam6ResultSnapshot::try_capture(&result)?;
let encoded = codec::to_vec(&snapshot)?;
let restored: FourFaam6ResultSnapshot = codec::from_slice(&encoded)?;
assert_eq!(restored, snapshot);
```

`try_capture` fallibly owns the borrowed options and profile identity and validates the copied result. It also checks that any sampled value belongs to the profile identity on the result. A manually resolved result is valid and has `sampling: null`; no synthetic trace is created. A sampled result carries the original profile trace and shared counters, without rerolling. Capture errors are reported as `FourFaam6ResultSnapshotError` (invalid configuration, allocation failure, profile/resolution error, or contradictory snapshot facts).

The snapshot exposes read-only accessors for the schema/FDN versions, raw ordered faces, options, identity, all detailed outcome facts, and optional sampled data. Repository tests establish deterministic `serde_json` round trips for manually resolved and sampled snapshots; they do not establish support for every Serde codec. Configuration list visitors are bounded and use sequence decoding (see the [configuration Serde note](phase-7-fourfaam6-config-serde.md)); the nested flat FDN trace has its own visitor and aggregate cap (see the [FDN trace Serde note](phase-7-fdn-trace-serde.md)). Test any other selected codec against the visitor methods and data shapes it must support.

## Version 1 wire shape and exact encoding

The snapshot is a transparent newtype: its wire form is the top-level object below, not an extra wrapper. Version 1 requires `schema_version: 1` and the currently supported FDN notation `fdn_version: 1`. Unknown versions, unknown object fields, invalid enum values, and missing required nullable fields are rejected. There is no implicit migration.

The top-level members are:

- `faces`: `{ "gold": u8, "white": u8, "black": u8, "red": u8 }`, with each face in `1..=6`; this is the ordered G/W/B/R sample order.
- `configuration`: `target_difficulty`, ordered `modifiers`, `advantage_sources`, and `independent_shifts`, `natural_criticals_enabled`, and `combined_shift_limit`. All signed `i64` values use canonical decimal strings. Each source list preserves order and is limited to 256 values; its bounded sequence visitor requirements are described in the [configuration Serde note](phase-7-fourfaam6-config-serde.md). The nullable shift limit is required: `null`, `{"kind":"symmetric","maximum":"N"}`, or `{"kind":"asymmetric","lower":"L","upper":"U"}`.
- `profile_identity`: the exact profile `namespace`, `identifier`, and positive `version`; validation requires the bundled canonical standard 4Faam6 identity.
- Exact result facts: `raw_total`, `net_modifier`, `raw_advantage`, `advantage_modifier`, `advantage_shift`, `total_modifier`, `modified_total`, `independent_shift`, `combined_shift`, `limited_shift`, and `applied_shift` are canonical decimal strings for `i128`. `matching_face` and `orientation` are required nullable fields. `advantage_state`, `natural_critical_event`, `initial_tier`, `final_roller_tier`, `compatibility_effect_tier`, and the boolean tier/success facts use their typed values (enum strings are snake case). `tier_index` and `compatibility_effect_index` are zero-based numeric indices in `0..=7`.
- `sampling`: required and either `null` for a manual result, or an object containing `raw_values`, `trace`, `budget_usage`, and `trace_usage`. The four `raw_values` are ordered G/W/B/R canonical decimal strings. Counter fields retain their integer types. The nested FDN trace uses the versioned flat trace envelope and exact rational encoding documented in [the FDN trace Serde note](phase-7-fdn-trace-serde.md).

Canonical signed decimal strings have no leading zeroes, plus sign, whitespace, or negative zero, and must fit the declared integer type. Wide exact rational numerators and positive denominators in the trace are canonical, reduced decimal-string fields. JSON-compatible codecs must not convert wide integer strings to floating-point numbers. Serde equivalence is semantic; different codecs need not produce byte-identical data. The engine does not define a digest or cryptographic canonical byte representation.

The snapshot, configuration, identity, and trace objects reject unknown fields. Nullable values such as `matching_face`, `orientation`, `sampling`, and `combined_shift_limit` must be explicitly present; omission is not equivalent to `null`.

## Validation and diagnostic limits

Deserialization validates supported versions, legal faces, bounded options, standard profile identity, and every stored derived 4Faam6 fact by re-resolving the ordered faces and options through the existing canonical standard resolver. It does not introduce another rules resolver.

For sampled results, validation also checks that the raw values equal the ordered faces; that the FDN trace and retained usage counters pass the existing checked trace/result APIs and match the bundled `4d6` expression; and that the trace is exactly one unmodified fixed pool with four initial samples. In creation order, those four sampled values must equal the snapshot's raw G/W/B/R values. Their checked exact integer total must equal `raw_total` and the trace's exact final scalar value. Thus a different but otherwise valid `4d6` trace cannot be substituted into this result snapshot.

Unlike generic ordered-batch `EvaluationResult` validation, this standard sampled snapshot represents one fixed declaration, so its local counters are checked exactly: `logical_draws` is four, and `trace_usage.entries` is ten (one scalar node, one pool, four samples, and four final-active snapshots). `raw_rng_calls` must be at least four, one for each six-sided draw; it may be larger when unbiased range reduction rejects candidates. The snapshot neither fabricates raw calls nor tries to infer the rejected words.

The `work_units` consistency check is limited to the standard profile's single unmodified `4d6` declaration under FDN v1's existing accounting: one structural node, the checked ten trace units, one sampling-record charge per sample, one reduction charge per final-active value, and one candidate charge per actual raw provider call. Thus the checked count is `1 + 10 + 4 + 4 + raw_rng_calls` for the canonical shape. This validates only fixed versioned accounting; it is not a general evaluator or replay of expression operators, profile calculations, or RNG behavior.

These are structural and diagnostic consistency checks, not evaluator replay. The snapshot does **not** prove that any RNG generated the trace, authenticate caller-supplied values, recreate RNG state, or provide exact continuation. It does not cryptographically protect stored data. Applications requiring provenance or integrity must use their own authenticated storage/signature mechanism. A trace validation success establishes agreement with the declared expression and local result facts only; it is not proof of RNG authenticity.

The nested FDN trace input/output hard bound is `MAX_SERDE_TRACE_UNITS = 1_000_000` logical trace units, applied by the existing flat trace visitor documented in the [FDN trace Serde note](phase-7-fdn-trace-serde.md). It is independent of expression policy and is not a byte-size or total-process-memory guarantee. Snapshot/configuration lists retain their separate 256-value per-list bound. The selected codec may impose additional input-size limits.

## Verification and release gates

The focused public round-trip, malformed-input, bounds, and sampled-trace substitution regressions are in `tests/serde_fourfaam6_result.rs` and require both features. The applicable focused and static/target checks are:

```text
cargo test --locked --offline -p fourfaam-dice-engine --features serde,expressions --test serde_fourfaam6_result
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
cargo check --locked --offline -p fourfaam-dice-engine --target wasm32-unknown-unknown --no-default-features --features serde,expressions
```

The project acceptance gates additionally require the applicable feature/target matrix. A bare WASM compile check is useful for portability but is not by itself evidence of supported WASM runtime behavior. Follow the project technical specification §14.3 and do not claim a target or codec has been verified without running its relevant gates.
