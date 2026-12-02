# Phase 7: FDN profile definition Serde

With the `serde` and `expressions` features, immutable `fdn::profile::Profile`
definitions, `ProfileIdentity`, `ProfileLimits`, and `PreflightLimits` support
Serde. This is format-independent data; applications select JSON, binary,
database, or other codecs. Deserialization is validation, not a way to bypass
`ProfileBuilder` invariants.

## Versioned profile envelope

A profile definition uses an engine-owned `profile_ir_version` field, currently
`1` (`fdn::profile::PROFILE_IR_VERSION`). It is independent of the nested
caller-owned identity (`namespace`, `identifier`, and nonzero `version`). Caller
versions are ordinary data: `2`, `u32::MAX`, and other valid nonzero values are
not rejected merely because the IR version is `1`. Unsupported engine IR
versions fail explicitly; the decoder never interprets them as caller versions.

The envelope contains the identity, all eight immutable `ProfileLimits` values,
and one ordered `declarations` sequence. Declarations are grouped as inputs,
samples, derived operations, then outputs, retaining each category's order.
Reference indices therefore remain positional and stable. The profile IR
contains only declared input types and maximum list shapes. It deliberately
omits inferred derived/output types, inferred list sizes, and aggregate sample
counts; those are recomputed by rebuilding the definition.

Each sample declaration embeds the existing versioned FDN `Expression` wire
object directly. It does not duplicate or reinterpret its AST schema. Its
signed `i128` literals and ordered custom face entries retain the expression
serializer's exact decimal representation and occurrence order.

## Validated decoding and nullable fields

Profile decoding validates identity strings and nonzero version, resource
policies, declaration names and uniqueness, sample shape, references, operation
types, list/index bounds, earlier-only derived dependencies, decision case
limits, and output references. It then invokes checked `ProfileBuilder`
constructors in declaration order and calls `build`; no serialized inferred
metadata is trusted. The existing profile semantics (including declaration
order, reusable sample references, and lazy decision results) are unchanged.

Every identity, limit, declaration, operation, and reference field is required.
There are no implicit defaults or optional/null fields in this profile
definition schema. Missing fields are errors; explicit `null` is not used as a
substitute for a required value. `ProfileIdentity` can also be serialized on
its own and is reconstructed through its checked constructor. Reusable resource
policies serialize all their caps and decode through `ProfileLimits::new` or
`PreflightLimits::new`, so a wire representation cannot widen the documented
hard ceilings or introduce a zero per-call budget.

## Wire resource bounds

The profile serializer/deserializer enforces `MAX_SERDE_PROFILE_UNITS` (one
million aggregate retained units). One unit covers each declaration, each
ordered decision case, each maximum-priority candidate, and every entry of an
embedded expression AST (scalar nodes, custom faces, modifiers, and function
arguments). The existing expression serializer independently caps each
embedded AST at `MAX_SERDE_AST_UNITS` (also one million). Profile input/sample/
derived/output collections also obey their individual profile v1 hard ceilings;
decision cases and candidate arrays have their own bounded visitors. Collection
size hints are not trusted for reservation, and bounded collections reserve
fallibly. Profile names and identity components are capped at 64 bytes on
input. The declaration visitor accounts aggregate nested structure before
retaining each decoded declaration.

The same aggregate rule is checked before serialization. A definition larger
than the profile wire cap returns a serialization error rather than emitting
truncated or partial IR. These are wire-safety bounds independent of a
profile's stricter runtime/evaluation policies.

## Verification

`tests/serde_fdn_profile.rs` covers custom and standard profile round trips,
caller identity/version independence, all retained sample/evaluation behavior
and scripted RNG consumption, wide signed custom face endpoints, validated
resource policies, and malformed identities, IR versions, references, types,
sample shapes, missing fields, and oversized declarations.
