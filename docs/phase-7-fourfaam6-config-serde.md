# 4Faam6 table and standard-options Serde

This feature-gated API is available with `serde` and `expressions` enabled at
`fourfaam_dice_engine::fourfaam6`. It covers outcome tables, percentage
configuration, validated 4Faam6 values, and an owned form of standard roll
options. It deliberately does not serialize detailed results, FDN profile
identities, traces, requests, engine persistence, or RNG state.

## Generic outcome tables versus percentages

`OutcomeTable<T>` serializes as an ordered sequence and accepts exactly eight
entries, tier 1 through tier 8. `T` supplies its own Serde implementation; the
generic table codec does not reinterpret or transform payload values. Invalid
sequence lengths and non-sequence shapes are rejected. Typed `RollerTier` and
`TierIndex` lookups retain their ordinary meaning after round trip.

The table and bounded configuration-list visitors request `deserialize_seq`.
At a fixed/list cap they probe for a possible extra element using Serde's
`IgnoredAny` before reporting an over-limit sequence; the table probes after
its eighth entry. A format's ability to decode these boundary cases therefore
depends on its `SeqAccess`/`IgnoredAny` support, as well as the payload type's
Serde implementation. This is a concrete visitor requirement, not a blanket
claim that binary formats are unsupported or supported. The contract tests use
`serde_json` only and do not establish interoperability with a binary codec.

`OutcomePercentages` is a separate engine-owned DTO with named `direct` and
`saving_throw` fields. Each field is an eight-entry array of canonical signed
decimal strings, so the complete `i128` range survives JSON `Value` without
numeric precision loss. The strings reject leading zeroes, `+`, `-0`, and
out-of-range values. The two tables remain independent; both are indexed by the
final roller-tier index. Custom save percentages are not inferred by inverting
the direct table. Thus the generic table format is suitable for arbitrary
caller-owned Serde payloads, while the percentage format has fixed named
semantics and a wide-integer wire encoding.

## Validated standard values

- `CombinedShiftLimit` is an explicit tagged object: `{"kind":"symmetric",
  "maximum":"2"}` or `{"kind":"asymmetric","lower":"-1",
  "upper":"3"}`. Wide signed bounds are canonical decimal strings. Decode
  calls the checked symmetric/asymmetric constructors, rejecting negative
  symmetric maxima, inverted ranges, and asymmetric ranges not containing zero.
  The discriminator is retained even when asymmetric bounds happen to be
  symmetric.
- `TierIndex` is a numeric zero-based value restricted to `0..=7`. Its checked
  `TierIndex::new` constructor returns `None` outside that range. Face role,
  roller tier, outcome, natural-critical event, and advantage-state enums use
  closed snake-case variant names.
- `FourFaam6Faces` is serialized as the named fields `gold`, `white`, `black`,
  and `red`, in sample-role order. Both serialization and deserialization
  reject values outside legal d6 faces `1..=6`; unknown and missing fields are
  rejected.

`FourFaam6Configuration` is the owned, validated Serde form of borrowed
`FourFaam6Options`. Its required `target_difficulty`, each source-list value,
and each shift-limit bound use canonical signed decimal strings in the exact
`i64` range. The three ordered source lists preserve order and independently
accept at most `MAX_SOURCE_VALUES_PER_LIST` (currently 256) values. Decoding
checks the bound before list growth and does not reserve based on untrusted
sequence size hints. No game mechanics are added by serialization.

All configuration fields are required, including nullable
`combined_shift_limit`: write an explicit JSON `null` for unlimited shifts;
omitting that field is malformed, not shorthand for unlimited. Capture borrowed
options with `FourFaam6Configuration::try_capture`, which checks every list
before allocating owned copies. `as_options()` borrows the preserved values for
ordinary sampled or manual adapter calls.

```rust,ignore
let owned = FourFaam6Configuration::try_capture(options)?;
let json = serde_json::to_string(&owned)?;
let decoded: FourFaam6Configuration = serde_json::from_str(&json)?;
let result = standard_profile()?.resolve([4, 3, 2, 3], decoded.as_options())?;
```
