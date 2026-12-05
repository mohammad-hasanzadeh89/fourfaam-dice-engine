# Phase 9 G1 — Native probability Serde

This note specifies the format-independent, version-1 native interchange implemented by `probability,serde`. It complements the Phase 7 Serde contracts without changing them. The engine defines Serde data models only: it does not select JSON or another codec, provide persistence, or promise byte-identical output between formats. Production code has no JSON dependency or format-specific DOM/transport.

## Wire forms

The schema version is the Serde `u16` integer `1`. A finite PMF, `ProbabilityLimits`, and `ProbabilityUsage` each carry their own required `schema_version` field. In a PMF the nested `usage` object is independently versioned too. A fraction is intentionally an unversioned field value; its adapter shape is the reusable exact-fraction shape below. All six custom struct visitors accept either a named map or a positional sequence in the corresponding `SerializeStruct` field order (including nested rows, fractions, usage, and duration). Positional forms have exact bounded arity; truncated and extra sequences are rejected.

```text
FinitePmf<T> = {
  schema_version: 1,
  rows: [{ outcome: T, mass: ExactFraction }, ...],
  failure_mass: ExactFraction,
  usage: ProbabilityUsage
}
ExactFraction = { numerator: signed-decimal-string,
                  denominator: positive-unsigned-decimal-string }
```

Rows are encoded in strict ascending outcome order. Every row outcome is unique and every successful mass is positive. Failure mass is nonnegative, and successful plus failure mass must equal exactly one. Empty rows with failure mass one are valid. Decoding never reorders or merges rows, drops a payload, or normalizes a fraction. It rejects a noncanonical input before reconstruction, then revalidates the ordered rows with the shared checked `FinitePmf::try_new` constructor.

`ProbabilityLimits` has the required fields `max_distribution_entries`, `max_intermediate_states`, `max_elementary_operations`, `max_numerator_denominator_bits`, `max_estimated_memory_bytes`, and `max_elapsed`. Every nullable policy cap is explicitly present as `null` (`None`) or a canonical unsigned decimal string (`Some(u64)`). This preserves `Some(0)` distinctly from `None` and preserves all of `u64` in JSON-compatible formats. `max_elapsed` is required and is either `null` or `{ seconds: u64-decimal-string, nanoseconds: u64-decimal-string }`; nanoseconds must be below 1,000,000,000. Seconds retain the complete `Duration` `u64` range.

`ProbabilityUsage` has required decimal-string `u64` fields `peak_distribution_entries`, `peak_intermediate_states`, `elementary_operations`, and `peak_estimated_memory_bytes`. These counters are exact diagnostics, not Serde integer tokens or policy inputs.

The public field adapter is `probability::serde_fraction::{serialize, deserialize}`. Apply it to a foreign `BigRational`/`ExactProbability` field with `#[serde(with = "fourfaam_dice_engine::probability::serde_fraction")]`. Numerator strings use canonical signed base ten (`0`, or an optional `-` and nonzero-leading digits); denominator strings use canonical unsigned base ten and must be positive. `+`, `-0`, leading zeroes, non-decimal characters, denominator zero/negative, and non-reduced pairs are rejected. Zero is exactly `0/1`. The adapter rejects invalid raw `BigRational::new_raw` values on serialization rather than normalizing them. It does not impose a schema version when used by itself.

All named-map forms reject unknown, duplicate, and missing fields. Positional struct sequences reject missing and extra elements. Versions other than 1 are errors in either form. Required nullable fields accept `null` but not omission. Decimal quantities must be strings; ordinary numeric JSON numbers are rejected for fractions, limits, usage, and duration components. Outcome `T` is governed by its own Serde implementation.

## Wire limits and reconstruction

These safety caps are separate from configurable operation-time `ProbabilityLimits` and cannot be disabled by encoded usage or by a caller's `unlimited()` policy:

| Wire validation | Bound |
|---|---:|
| PMF successful rows | 100,000 |
| Absolute numerator or denominator bit length | 65,536 bits each |
| Decimal characters in one fraction component | 19,730 |
| Combined fraction decimal characters per PMF or standalone fraction | 8 MiB |
| Euclidean reduction-check iterations per fraction | at most `2 * 65,536 + 1` |

Decimal byte capacity is charged before lexical parsing and before `BigInt` parsing. Each parsed component is checked for its actual bit length before the bounded Euclidean reduction test. The decimal limits bound BigInt conversion input and the gcd test has a deterministic iteration ceiling; arithmetic is never performed on an unchecked raw ratio. The standalone adapter creates its own 8 MiB fraction budget. A PMF shares one budget across every successful and failure fraction.

The row visitor ignores sequence size hints and grows its row vector fallibly one element at a time. At the row cap it probes for one more item with a rejecting `DeserializeSeed`; if present, the seed returns the cap error before invoking any method on that element's deserializer. The shared bounded-vector helper uses the same early-reject probe. No reservation is based on an untrusted size hint. The serializer checks caps in a streaming validation pass and emits rows directly; it does not build an unbounded temporary list. Fractions and decimal values are likewise emitted without building decimal-string collections.

After wire grammar/order checks, PMF reconstruction uses `FinitePmf::try_new` with `ProbabilityLimits::default()` and a fresh `ProbabilityControl`. Those fixed native limits—including entry, intermediate-state, elementary-operation, integer-bit, and estimated-memory policies—are independent of any metadata in the payload. This intentionally means a payload within the outer wire grammar can still be rejected if the common PMF constructor's bounded validation work is exhausted. Reconstruction also checks exact total mass. The decoded usage is then retained only for lossless diagnostic round-trip; the one basic consistency rule enforced is that its distribution peak cannot be smaller than the encoded PMF row count. No other usage counter affects parsing, allocation, or validation.

## Resource and portability contract

The implementation is available only when both `probability` and the existing optional `serde` capability are active. It uses `alloc`, Serde's data model, and the existing exact integer/rational dependencies; it has no `expressions` requirement and serializes no callback, clock provider, or other `ProbabilityControl` state. The API bounds `FinitePmf<T>` serialization by `T: Ord + Serialize` and deserialization by `T: Ord + Deserialize<'de>`.

The wire bounds constrain the PMF outer row count, fraction digits/bits, and engine-owned fraction scratch, not arbitrary generic outcome payloads. A custom `T` deserializer or `Ord` implementation may allocate, recurse, panic, or take arbitrary time; the engine cannot place an allocator/RSS or latency bound on caller code or on format-specific buffers. Serde formats may allocate input strings (for example escaped text) before calling the visitor, and output formats may buffer serialized bytes. Therefore the 8 MiB figure is a bound on accepted fraction decimal data, not a process-wide memory bound. The common PMF constructor's estimated-memory policy is also an engine estimate, not allocator accounting or a hard RSS guarantee. Output formats still need to support the selected `T` and exact decimal strings; failure is reported through their Serde error channel. The positional-struct regression tests use `serde_json` arrays to exercise Serde's sequence visitor path; they are not a claim that a particular binary codec or transport is supported.

The crate-internal helpers intentionally prepared for G2 are in `probability::serde_probability` (the module itself stays private):

- `MAX_SERDE_PROBABILITY_ROWS`, `MAX_SERDE_PROBABILITY_MEMBER_BITS`, `MAX_SERDE_PROBABILITY_COMPONENT_DECIMAL_BYTES`, and `MAX_SERDE_PROBABILITY_DECIMAL_BYTES` expose the policy constants within the crate.
- `DecimalByteBudget::new`, `DecimalByteBudget::charge`, and `DecimalByteBudget::used` provide a shared checked aggregate decimal-byte budget.
- `FractionSeed { budget: &mut DecimalByteBudget }` is a `DeserializeSeed` for the canonical, reduced exact-fraction map; use one budget across a DTO's fraction fields.
- `deserialize_required_option` is the required-nullable field helper; omission remains the surrounding struct visitor's missing-field error.
- `deserialize_bounded_vec(deserializer, maximum)` decodes a bounded sequence without trusting `size_hint`, reserving incrementally and rejecting an excess item before invoking its value deserializer.

These helpers do not define G2 DTOs or analytical/profile codecs. No JS/TS transport is added in G1.

## Phase 9 G2 — Concrete native codecs

G2 adds version-1 Serde implementations for the concrete probability types listed below. This remains format-independent native Serde interchange: the engine does not choose JSON, a binary codec, persistence, or a web transport. G2 does not change the G1 PMF, limits, usage, or fraction contracts above.

### Feature gates and version fields

The probability module requires `probability`. Enable `serde` as well for the concrete codecs. `ExplodingStandardDie` serialization/deserialization is available with `probability,serde` and does not require `expressions`. `ProfileScalar`, `ProfileOutcome`, and `FourFaam6Statistics` exist under `probability,expressions`; their codecs therefore require all three of `probability,expressions,serde`. The concrete records use a required numeric Serde `u16` field named `version`, value `1`; this is distinct from the G1 nested `ProbabilityUsage.schema_version`, also numeric `u16` value `1`.

The custom struct codecs accept either named maps or positional struct sequences. Maps may present fields in any order, but reject unknown, duplicate, and missing fields. Positional sequences follow the exact `SerializeStruct` order in this table and reject both truncation and extra elements. These are struct conventions, not a promise of byte-level ordering for a particular format.

| Type | Named fields and positional order |
|---|---|
| `ExplodingStandardDie` | `version`, `sides` |
| `ProfileOutcome` | `version`, `values` |
| `FourFaam6Statistics` | `version`, `joint`, `initial`, `failure_mass`, `expected_direct_percentage`, `expected_saving_throw_percentage`, `usage` |
| nested `ProbabilityUsage` | G1 order: `schema_version`, `peak_distribution_entries`, `peak_intermediate_states`, `elementary_operations`, `peak_estimated_memory_bytes` |
| nested fraction | G1 order: `numerator`, `denominator` |

`ExplodingStandardDie.sides` is a canonical unsigned decimal string retaining the full `u64` range; JSON numeric tokens are not accepted. The sides must be greater than one, as checked by `ExplodingStandardDie::new`. For example, `{"version":1,"sides":"18446744073709551615"}` is the exact JSON value asserted by the concrete Serde test. The serialized value records the analytical die definition, not an outcome table or truncated PMF.

`ProfileOutcome.values` is a nonempty ordered sequence of one through eight externally tagged `ProfileScalar` values. Tags are exactly `integer`, `boolean`, and `optional_integer`. An integer is a canonical signed decimal string in the `i128` range; a Boolean is a Boolean value; an optional integer is `null` or such a decimal string. The sequence order and duplicate values are preserved. `ProfileScalar` used by itself has the same externally tagged representation but no version field; its enclosing `ProfileOutcome` supplies versioning. Serde formats that identify enum variants by unsigned numeric indices are also accepted, using `0` for `integer`, `1` for `boolean`, and `2` for `optional_integer`, matching the indices supplied to `serialize_newtype_variant`. Unknown indices and non-name, non-unsigned identifiers are rejected before the variant payload is decoded. This adds no JSON map/sequence wire form and makes no interoperability claim for a particular codec.

### 4Faam6 statistics layout and reconstruction

`FourFaam6Statistics.joint` is always a sequence of exactly three rows by eight fraction values. Its row order is natural-critical event `None`, `Failure`, `Success`. Within each row, and in the eight-element `initial` sequence, tier order is ascending roller tier: `CriticalFailure`, `NegativeFailure`, `NeutralFailure`, `PositiveFailure`, `NegativeSuccess`, `NeutralSuccess`, `PositiveSuccess`, `CriticalSuccess` (tiers 1 through 8). `joint` columns are final roller tiers; `initial` is the pre-shift initial roller-tier marginal. Each fraction uses the G1 exact fraction map or two-element positional form. The nested `usage` value uses its G1 versioned contract. Fraction arrays have fixed arity and reject missing or extra rows/elements.

The wire fields are sufficient statistics, not a dump of every internal field: natural-event marginals and final-tier marginals are not separately encoded. Decoding reconstructs those two derived marginals from `joint`; serialization first checks that the in-memory derived marginals agree with it. Validation requires all joint, initial, and failure masses to be nonnegative and on the exact `1/1296` ordered-history lattice. Joint successful mass plus `failure_mass` must equal one, and the sum of `initial` must equal joint successful mass. In particular, failure is retained, not conditioned away. The exact signed percentage-point expectations are not divided by 100 and are not renormalized: they represent successful contributions over the original 1,296 histories.

Let `S` be the integer number of successful histories represented by `joint`. Each expectation must be on the `1/1296` lattice and lie inclusively between `S * i128::MIN / 1296` and `S * i128::MAX / 1296`. This bounds possible signed contributions. The wire value does not include the profile options or either outcome table, so decoding can validate the lattice and bounds but cannot recalculate or authenticate that the expectations came from those inputs. The generating API indexes the supplied direct and saving-throw tables independently by final roller tier, as required by the 4Faam6 profile contract.

`usage` is required and parsed with the G1 canonical decimal-string `u64` fields and exact G1 field/version checks. It is unauthenticated diagnostic data: the statistics decoder stores it as supplied and does not use it as a budget, a reconstruction hint, or authorization to skip validation; unlike the G1 finite-PMF-specific peak/row consistency rule, the statistics codec imposes no cross-check on its counters. Wire data likewise cannot authenticate a profile, options, tables, or analysis provenance.

### Concrete decoding bounds

The G1 fraction member-bit, canonical decimal, reduced-form, and bounded gcd rules apply to every fraction here. A single `FourFaam6Statistics` value shares one 8 MiB decimal-character budget over all 35 fractions (24 joint masses, eight initial masses, failure mass, and two expectations); each numerator/denominator component is limited to 65,536 bits and 19,730 decimal characters. The fixed arrays bound fraction count independently of `ProbabilityUsage` and of configurable operation-time `ProbabilityLimits`.

A `ProfileOutcome` shares an 8 MiB decimal-character budget across its scalar integers, accepts at most eight values, and validates each integer string as canonical and within `i128` (at most 40 characters). Its vector is fallibly grown one element at a time without trusting a sequence size hint. At the eight-value limit, the decoder probes for one excess item with a rejecting seed before invoking that item's deserializer. A standalone scalar decode has its own bounded decimal budget. `ExplodingStandardDie.sides` has the canonical unsigned `u64` limit of at most 20 decimal characters. These limits constrain engine-owned decoding of these concrete fields; the G1 caveats about format buffers and process-wide memory still apply.

### Infinite analytical scope and platform boundary

`ExplodingStandardDie` describes one standard die with an unbounded explosion on its maximum face, so it has infinite support and is never serialized as a finite PMF. Its mathematical successful range is `(1, unbounded)` with support holes: for `n = k * sides + r`, `0 <= r < sides`, `probability_of(n)` is zero when `r = 0`, otherwise `1 / sides^(k + 1)`. It also exposes exact inclusive cumulative probability and exact expectation `sides * (sides + 1) / (2 * (sides - 1))` (for example, `1d6!` has expectation `21/5`). The `probability_of`, `cumulative_probability`, and `expectation` queries take probability limits/control and do not consume RNG state or runtime draw budget. Under `expressions`, `from_expression` accepts only a validated single standard die with exactly one unbounded maximum-face explosion (including an equivalent explicit maximum-face condition); other valid FDN shapes return an explicit unsupported-analysis error. This preserves the distinction in §16.8 between mathematical infinite analysis and finite runtime budgets; no tail cutoff or truncated distribution is encoded.

The candidate's concrete codec tests use `serde_json` only: JSON objects exercise map visitors, and JSON arrays exercise positional sequence visitors and fixed nested arities. Those checks show that these JSON shapes reach the tested Serde visitors; they do not prove that a particular binary codec implements the requested map, sequence, identifier, or enum behavior. Select and test a codec against the DTOs and outcome type actually used. This is not binary-codec interoperability, a WASM-runtime result, or Node/browser behavior. No JS/TS probability transport or runtime support claim is made by G2.
