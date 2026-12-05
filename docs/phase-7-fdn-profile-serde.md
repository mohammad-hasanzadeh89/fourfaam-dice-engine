# Phase 7: FDN profile definition Serde

With the `serde` and `expressions` features, immutable `fdn::profile::Profile`
definitions, `ProfileIdentity`, `ProfileLimits`, and `PreflightLimits` support
Serde. These are Serde data models; applications select and add their own
format/codec. This does not certify every codec: deserialization is validation,
not a way to bypass `ProfileBuilder` invariants, and compatibility depends on
the methods and value shapes requested by the DTO visitors.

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

Declarations and pure operations use Serde's **externally tagged** enum wire:
each is a one-key object whose key is the snake-case variant and whose value is
that variant's payload. For example, a sample declaration is
`{"sample":{"name":"roll","expression":...}}`, and a sum operation is
`{"sum":{"values":{"type":"sample_list","sample":0}}}`. References use
their actual **internally tagged** form: `{"type":"sample_list","sample":0}`,
`{"type":"sample_index","sample":0,"index":0}`,
`{"type":"input","slot":0}`, or `{"type":"derived","slot":0}`. Input
types are also internally tagged, for example `{"type":"integer"}`. These
shapes are part of the current profile IR; declarations or operations are not
encoded as objects with a `type` discriminator.

Each sample declaration embeds the existing versioned FDN `Expression` wire
object directly. It does not duplicate or reinterpret its AST schema. The AST
uses `schema_version`, `fdn_version`, `root`, and a flat `entries` sequence;
node and auxiliary entries use a `type` discriminator. Its signed `i128`
literals and ordered custom face entries retain the expression serializer's
exact decimal representation and occurrence order.

A complete small example (one `3d6` sample, a typed sum operation and output)
is:

```json
{
  "profile_ir_version": 1,
  "identity": {"namespace": "example", "identifier": "sum-d6", "version": 1},
  "limits": {
    "max_inputs": 32,
    "max_samples": 8,
    "max_derived": 256,
    "max_outputs": 64,
    "max_list_length": 1024,
    "max_sample_values": 4096,
    "max_input_list_values": 4096,
    "max_work_units": 100000
  },
  "declarations": [
    {
      "sample": {
        "name": "roll",
        "expression": {
          "schema_version": 1,
          "fdn_version": 1,
          "root": 0,
          "entries": [
            {
              "type": "node",
              "id": 0,
              "kind": {
                "type": "dice_pool",
                "count": 3,
                "faces": {"standard": {"sides": 6}}
              }
            }
          ]
        }
      }
    },
    {
      "derived": {
        "name": "total",
        "operation": {
          "sum": {"values": {"type": "sample_list", "sample": 0}}
        }
      }
    },
    {
      "output": {"name": "total", "source": {"type": "derived", "slot": 0}}
    }
  ]
}
```

The `sample_list` reference reuses the already-declared ordered sample; it does
not declare another roll. The sample and derived slots are independently
zero-based in their respective categories.

## Codec method requirements

The profile definition's internally tagged `InputType` and `ValueRef`
representations are handled by the handwritten `WireInputType` and
`WireValueRef` visitors. Their `Deserialize` implementations request
`deserialize_any` and accept the tagged map form; they do not provide a
positional-sequence fallback. A deserializer that does not implement
`deserialize_any` cannot decode these profile-definition values. Some
non-self-describing codecs may have that limitation, but compatibility must be
checked for the specific codec rather than inferred for all binary formats.
The profile Serde tests exercise these forms with `serde_json`; they do not
establish binary-codec interoperability.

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
input. During nested decoding, the declaration visitor passes the remaining
profile headroom (after reserving the current declaration's unit) into the
embedded expression, decision-case, and priority-index bounded visitors. Each
nested entry is checked against that remaining budget before its type is
decoded; the decoded declaration's measured nested cost is then charged before
it is retained. This is not an after-decoding-only aggregate check.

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
