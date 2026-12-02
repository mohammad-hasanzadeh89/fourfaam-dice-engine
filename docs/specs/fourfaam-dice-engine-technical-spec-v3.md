# 4Faam Dice Engine — Technical Specification

**Target release:** 0.1.0  
**Document revision:** 3 — final development baseline  
**Status:** All 12 technical design decisions retained; FDN-defined 4Faam6, revised milestone order and probability-last delivery incorporated. Implementation defaults remain delegated where marked.  
**Project:** `fourfaam-dice-engine`  
**Language:** Rust  
**License:** MIT

## 1. Purpose and scope

Build a standalone, lightweight, polymorphic dice and mathematical utility library, independent of Fable Dungeoneer and any game engine. The same core implementation must support native Rust and WebAssembly, with official JavaScript/TypeScript bindings from the first public release.

The functional scope already established by the owner includes arbitrary-sided dice, formula-based dice expressions with composable dice-pool operators (see section 16), the complete existing 4Faam6 ruleset, additive modifiers, advantage/disadvantage and double variants, stackable tier shifts with configurable limits, independent customizable direct and saving-throw outcome tables, generic custom outcome tables and accessible tier indices, all four rounding modes with configurable minimum magnitude, exact probability analysis for generic dice and 4Faam6, detailed roll results, serialization, and reproducibility.

**Authoritative rules:** Use the accompanying `4Faam6-Dice-System-v0.1.0.md` (especially §§2–7) as the normative rules and mathematical reference for standard 4Faam6. This technical document specifies the engine, FDN, optional customization and development order; it does not silently change the standard rules. Section 16 specifies generic FDN, and section 17 specifies how 4Faam6 is defined using FDN. Resolve actual material conflicts with the owner; ordinary implementation details are delegated to the developer. Fable Dungeoneer is a consumer, not a dependency or the source of generic dice rules.

### Design principles

- Provide mechanisms, not an application framework. Applications own RNG instances, game state, persistence, scheduling and orchestration.
- One mathematical implementation shared by all API styles and language bindings. FDN is the canonical expression and rule-definition layer above the universal dice and numerical primitives; 4Faam6 is a bundled FDN rules profile, not a parallel dice engine.
- Safe, useful defaults with developer control; no hidden global RNG or mutable global state.
- Exactness, reproducibility, portability, and clear errors take precedence over undocumented shortcuts.
- Keep dependencies minimal, justified, modular, and permissively licensed.

## 2. Approved decision register

| # | Topic | Approved choice |
|---|---|---|
| 1 | RNG | B — ChaCha8 default + Bring Your Own RNG (BYOR) |
| 2 | Seeds | B — Full deterministic derivation; no stream registry |
| 3 | Dependencies | B — Selective modular dependencies; permissive licenses only; official WASM support |
| 4 | Serialization | B — Versioned, format-independent serialization |
| 5 | Rounding | C — Directional and magnitude conventions; magnitude default for 4Faam6 |
| 6 | Expression limits | B — Configurable limits and mandatory mathematical safeguards |
| 7 | Computation limits | B — Configurable exact analysis; no automatic approximation |
| 8 | Cargo features | B — Modular capabilities with sensible defaults |
| 9 | API | C — Hybrid functional and engine APIs, strongly typed and composable |
| 10 | Determinism | B — Versioned cross-platform determinism |
| 11 | Distribution | B — Rust and web from first public release; npm name deferred |
| 12 | License | A — MIT (not dual licensing) |

**Subsequent owner direction (revision 3):** define 4Faam6 using FDN; prioritize Universal Dice → FDN → Numerical Utilities; implement production exact probability analysis as the final major functional milestone. Preserve the independent outcome tables and configurable maximum tier shift agreed earlier. The declarative profile representation in §17 is the proposed implementation interpretation of the FDN requirement, not a new general-purpose scripting language.

## 3. RNG and seed architecture (decisions 1–2)

### Binding requirements

- Use ChaCha8 as the default built-in generator. Do not implement a catalog of alternative RNGs.
- BYOR: accept externally owned/implemented RNGs through a small standard-compatible abstraction, using traits and generics where appropriate. Basic rolling must not require serialization, stream derivation, cloning, or cryptographic RNG capabilities.
- Expose advanced capabilities separately for providers that support them. Built-in RNG supports independent numeric streams and portable state restoration.
- Keep stable, unbiased integer-to-die sampling under the engine's control. Define the exact raw RNG consumption contract, including rejection behavior and evaluation order, rather than relying on an unversioned third-party distribution algorithm.
- Support integer seeds, UTF-8 string seeds, raw 256-bit seeds, host-entropy seeds, numeric stream identifiers, named child seeds and hierarchical derivation.
- Derivation must be stateless and independent of derivation order; it must never advance the parent RNG. Use unambiguous, typed/domain-separated encodings and version the derivation contract.
- Applications own RNG instances and stream organization. No internal stream registry, global counter or automatic application-state management.
- For BYOR, determinism is conditional on the provider supplying the same raw values under the documented interface. Snapshot/stream capabilities are conditional on provider support.

### Recommended implementation

Use `rand_core` for interoperability, `rand_chacha` for ChaCha8, and BLAKE3 for deterministic seed derivation. Define canonical byte order, type tags, string encoding, raw seed handling, stream semantics and test vectors. Numeric ChaCha8 streams and derived child seeds are separate mechanisms. A seed derived from host entropy is reproducible only after its resulting seed is recorded. ChaCha8 is a game RNG default, not a security API; do not claim that predictable seeds protect adversarial multiplayer outcomes.

## 4. Dependencies and platform support (decision 3)

Use established crates for foundational algorithms and arbitrary-precision mathematics, while implementing dice mechanics, parsing, rounding rules, probability algorithms and sampling contracts internally.

| Candidate direct dependency | Purpose |
|---|---|
| `rand_core` | RNG interoperability |
| `rand_chacha` | Optional built-in RNG |
| `blake3` | Optional seed derivation |
| `getrandom` | Optional host entropy |
| `serde` | Optional serialization |
| `num-bigint`, `num-rational`, `num-traits` | Optional exact probability arithmetic; choose checked exact rational arithmetic for default expressions as described in section 16 |

This list is a proposed implementation, not a fixed dependency count or version lock. Select compatible maintained versions; audit direct and transitive dependencies. Prefer pure Rust where practical. No mandatory async runtime, networking, database, game engine or JavaScript dependency in the core.

WebAssembly support is a release requirement, including browser and Node.js bindings. Keep host entropy and JavaScript-specific adapters behind appropriate features or in the wrapper. Validate feature/target combinations; do not assume a native entropy configuration automatically works on WASM. `no_std + alloc` compatibility is desirable where practical, not a v0.1.0 release requirement.

## 5. Serialization (decision 4)

Use optional Serde support. Serialize public data wherever applicable: seeds, dice definitions, expressions, FDN rule profiles and their versions, configurations, modifiers, outcome tables, detailed roll results, exact probability distributions, limits and built-in RNG snapshots. Custom types participate subject to their own serialization support.

The engine owns a stable snapshot schema instead of exposing an upstream crate's internal representation. Include, as appropriate, snapshot schema version, RNG algorithm/version, sampling version, seed, stream identifier, and word position (plus any state necessary for exact restoration). Preserve relevant deterministic rules/derivation versions in the associated configuration or replay metadata. Validate decoded state; unsupported versions must produce explicit compatibility errors.

Use format-independent data models; applications choose JSON, binary formats, databases, files or other storage. No persistence manager, compression framework or database integration.

For JS/WASM, retain precision: small integers may use `number`, wide integers use `bigint` in JS and decimal strings in JSON-compatible representations, seeds may use byte arrays/hex, and exact probabilities use numerator/denominator representations without precision loss. Specify canonical external encodings and adapters, and verify round trips. Serde formats need semantic equivalence, not byte-identical encoding across formats.

## 6. Rounding (decision 5)

Support both conventions and all four modes. Directional Down/Up mean floor/ceiling, and directional Half Down/Up select the lower/higher integer at an exact tie. Magnitude-based operations round the absolute value and restore the original sign, so Down/Up mean toward/away from zero and Half Down/Up break ties toward/away from zero.

| Mode | +2.3 | +2.5 | +2.7 | Directional -2.3 / -2.5 / -2.7 | Magnitude -2.3 / -2.5 / -2.7 |
|---|---:|---:|---:|---|---|
| Down | 2 | 2 | 2 | -3 / -3 / -3 | -2 / -2 / -2 |
| Up | 3 | 3 | 3 | -2 / -2 / -2 | -3 / -3 / -3 |
| Half Down | 2 | 2 | 3 | -2 / -3 / -3 | -2 / -2 / -3 |
| Half Up | 2 | 3 | 3 | -2 / -2 / -3 | -2 / -3 / -3 |

Minimum magnitude is independently configurable and applied after rounding. Genuine zero stays zero. For a nonzero input whose rounded magnitude is below the configured minimum, use the original sign times the minimum magnitude. Disabling the minimum allows nonzero inputs to round to zero normally. Use exact integer/rational arithmetic where possible, and document invalid input and overflow behavior.

**Default 4Faam6 configuration:** Half Up, magnitude convention, minimum magnitude 1. All settings customizable. The rounding utility is independently reusable outside 4Faam6. Generic rounding defaults, if exposed, must be documented rather than silently inheriting game-specific rules.

## 7. Expression limits (decision 6)

Support safe defaults, independent configurable resource limits, and explicit disabling of eligible resource limits for trusted workloads. Mathematical validity, representational bounds, checked arithmetic, division-by-zero checks and memory/stack safety are never optional. Use iterative or otherwise safe algorithms where necessary; disabling a policy limit must not expose unchecked recursion or arithmetic.

Provisional initial defaults, subject to benchmark and implementation review:

| Limit | Initial suggestion |
|---|---:|
| Expression source length | 4,096 bytes |
| Expression nodes | 1,024 |
| Nesting depth | 64 |
| Total dice draws per evaluation (including rerolls and explosions) | 10,000 |
| Maximum sides per die | `u64::MAX`, within supported representation |

Validate before consuming RNG state wherever possible. Runtime failures may advance an RNG; no implicit rollback guarantee for BYOR. Never silently truncate, clamp, reduce dice counts or return a false result. Report structured errors for invalid syntax, invalid dice, limits, overflow, division by zero and other relevant failures.

Apply validation/budgets to parsed and programmatically constructed expressions as appropriate, not merely string parsing. Include raw RNG rejection/draw work, modifier work, custom face lists, trace allocations and recursion/chain processing in the limits; see section 16. Document expression evaluation and arithmetic semantics and verify them against the functional reference. The proposed `u64` sides range must be reconciled with result types and checked intermediate arithmetic.

## 8. Exact probability computation limits (decision 7)

Return exact mathematical results or a structured failure. Never silently approximate. Use arbitrary-precision integer/rational arithmetic and efficient exact algorithms (e.g., convolution, dynamic programming, aggregation) rather than unnecessary brute force.

Provide independently configurable computation budgets, cooperative cancellation, and progress hooks. No mandatory async runtime or threading. Support running expensive work inside application-managed Web Workers; do not assume synchronous WASM execution can receive main-thread cancellation messages without a suitable application mechanism. Deterministic operation budgets are preferable to time alone.

Provisional defaults:

| Limit | Initial suggestion |
|---|---:|
| Distribution entries | 100,000 |
| Intermediate states | 1,000,000 |
| Elementary operations | 10,000,000 |
| Numerator/denominator bit length | 65,536 bits |
| Estimated working memory | 64 MiB |
| Time limit | Disabled by default |
| Cancellation | Available |

These values require native and WASM benchmarking. Define what is counted; memory limits are engine estimates, not process-wide hard caps. Check budgets before expensive allocations/operations where possible. Document cancellation and timeout limitations. Exact probability analysis must not consume RNG state. No automatic Monte Carlo fallback; an explicit approximate module is deferred beyond initial scope. For the expanded FDN grammar, implement finite exact distributions and supported analytical queries for infinite-support expressions as specified in section 16. Return explicit errors for unsupported queries or exhausted budgets; never claim unsupported analysis is exact.

## 9. Cargo features and workspace (decision 8)

Provide a lightweight always-available core (universal dice, RNG abstraction, rounding, errors), optional capabilities, sensible defaults, and a `full` preset. The proposed features are:

| Feature | Default | Purpose |
|---|---|---|
| `std` | Yes | Standard library integrations |
| `chacha8` | Yes | Built-in RNG |
| `seed-derivation` | Yes | Derivation utilities |
| `fourfaam6` | Yes | Bundled standard FDN rule profile and typed 4Faam6 adapters; depends on FDN semantics |
| `expressions` | Yes | Formula parser/evaluator |
| `serde` | Yes | Serialization |
| `entropy` | Yes | Host entropy |
| `probability` | No | Exact probability analysis |
| `full` | No | All supported capabilities |

Names and dependency edges are suggested; refine during implementation. The `fourfaam6` feature must include the shared FDN semantic/profile evaluator, never an alternative resolver. Text parsing may be separately gated if the bundled profile is compiled or loaded as a validated typed definition. Features are additive. Enabling unrelated capabilities must not change deterministic output. BYOR must work without `rand_chacha`. Exact probability should be usable with the relevant rule/expression features and independently for core dice. Document feature relationships and supported target configurations. Avoid needless fragmentation.

Proposed workspace:

```text
fourfaam-dice-engine/
  Cargo.toml
  crates/
    fourfaam-dice-engine/
    fourfaam-dice-engine-wasm/
  examples/
  docs/
  LICENSE
  deny.toml
```

Keep core portable; wrapper owns JavaScript/TypeScript interoperability and generated declarations. Future language bindings may reuse the same core but are not required initially.

## 10. Public API design (decision 9)

Provide independent functional APIs taking explicit RNG/configuration inputs and a convenient stateful `DiceEngine`-style API for repeated operations. Both delegate to the same underlying implementation. No mandatory singleton, global RNG, dynamic dispatch, or unnecessary allocations. Independent instances can be thread-safe where their component types permit it.

Use validated structs, enums, generic outcome tables, reusable configuration/builders where helpful, typed result structures, and structured error enums. Expose reusable parsed expressions and programmatic expression construction. Use polymorphism where valuable, not indiscriminately. Advanced mathematical utilities should be independently accessible.

Roll results should expose individual dice, total and applicable intermediate data. For 4Faam6 expose relevant modifiers, selections, original/final tiers and outcomes according to the existing functional specification and §17. Expose a typed profile request alongside generic dice and FDN expression requests, through both explicit-RNG functional APIs and the stateful engine API. No panics for ordinary invalid input. Document public APIs, ownership, error behavior, resource use and RNG consumption.

Illustrative only (not fixed signatures):

```rust
let result = roll_dice(&mut rng, 4, 6)?;
let mut engine = DiceEngine::with_rng(rng);
let expr = DiceExpression::parse("2d20+5")?;
let result = engine.evaluate(&expr)?;
```

Finalize idiomatic Rust signatures and WASM ergonomics during implementation; keep the owner's required capabilities intact.

## 11. Versioned determinism (decision 10)

Identical supported algorithm versions, initial state/seed, stream, configuration and operation sequence must produce identical raw RNG values, dice samples, expression results, rounding, 4Faam6 outcomes, exact probabilities and restored state across supported native and WASM platforms. BYOR is conditional on equivalent raw RNG inputs and behavior. Entropy generation, elapsed time, cancellation and custom external logic are not intrinsically deterministic; document those boundaries.

Version deterministic behavior separately from crate releases. Initial contracts may use version 1 for RNG, seed derivation, dice sampling, mathematical rules, FDN notation, FDN rule-profile schema and snapshot schema. Record the bundled 4Faam6 rule profile identity and version; custom profile replay requires the same definition (or a canonical identity plus a verified matching definition). Freeze and document each version's observable behavior, including evaluation order, canonical encoding, RNG consumption and numerical semantics. Avoid platform-sized persisted integers and nondeterministic iteration order where it affects results. Unrelated feature flags must not alter outcomes.

Any intentional behavior change requires a new applicable contract version and documentation. Support historical versions according to a documented compatibility/migration policy, and reject unsupported versions explicitly. Do not silently reinterpret old snapshots or replays. This is not a promise to support all historical algorithms indefinitely.

Golden test vectors must be independently verified and committed. Test native Linux x86-64/ARM64, Windows, macOS, browser WASM and Node.js WASM in the proposed CI matrix. The supported target matrix must be explicitly documented and actual verification required before claiming support.

## 12. Naming and distribution (decision 11)

- Project display name: 4Faam Dice Engine.
- Repository and Rust core package: `fourfaam-dice-engine`; Rust import `fourfaam_dice_engine`.
- WASM wrapper crate: `fourfaam-dice-engine-wasm`.
- First public release: 0.1.0; Rust and official web packages together, with JavaScript/TypeScript declarations, browser and Node.js compatibility, documentation and automated release pipeline.
- Synchronize core and official wrapper/package versions initially. Follow SemVer for public APIs alongside separately versioned deterministic contracts.
- **npm package name intentionally deferred until publication.** Do not finalize either `fourfaam-dice-engine` or `@fourfaam/dice-engine` without owner decision. Check registry and scope availability before publication; availability is not confirmed.
- Plan Rust distribution via crates.io and docs.rs, web distribution via npm. Do not publish or reserve names without explicit owner authorization. No Python/C/C++ bindings required for 0.1.0.

## 13. Licensing (decision 12)

License the project's core library and official wrapper under **MIT only**. Set `license = "MIT"` in Cargo package metadata and `"license": "MIT"` in npm metadata. Include the complete MIT license text and the correct owner-provided copyright attribution; do not invent a legal holder or year. Document contribution licensing and preserve required third-party notices. Software licensing does not automatically cover separately controlled games, artwork, lore, logos or trademarks.

All direct and transitive dependencies must be available under permissive open-source terms. This applies to Rust and npm dependency trees; audit development/build dependencies as well. A dependency offering an acceptable permissive license as one alternative may be used under that alternative, subject to its obligations. MIT licensing of this project does not remove obligations attached to dependencies.

Initial proposed allowlist: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib. Additional genuinely permissive licenses require review before admission. Reject copyleft (GPL, LGPL, AGPL, MPL), proprietary and unknown/unreviewed licenses. Use `cargo-deny` or equivalent and an npm license audit in CI. Retain third-party attributions where required. The allowlist is not an exhaustive definition of permissive licensing.

## 14. Implementation and release gates

### 14.1 Development order — usable milestones

Build in the following order. Each phase delivers tested, documented functionality that can be consumed locally before the first public release. The order is a delivery priority, not a prohibition on implementing small shared prerequisites earlier. Do not defer correctness tests, platform smoke tests, version contracts, error handling or limits until the end.

| Phase | Deliverable | Depends on | Exit condition / immediate use |
|---:|---|---|---|
| 1 | Deterministic RNG and Universal Dice | None | Seeded, unbiased, reusable general dice and randomness; usable for dungeon generation, loot, encounters and blessings. |
| 2 | FDN language | 1; minimal checked arithmetic/rounding primitives as needed | Parse, build, format and evaluate composable FDN; all requested operators and traces work. |
| 3 | Numerical utilities | Shared primitives started in 2 | Standalone exact arithmetic, scaling and complete configurable rounding utilities. |
| 4 | 4Faam6 as an FDN rule profile | 1–3 | Canonical profile and typed adapter resolve all eight tiers correctly, including manual inputs. |
| 5 | Outcome tables and effect helpers | 3–4 | Independent direct/save defaults, custom mappings, scaling and tier access complete; combat math usable. |
| 6 | Unified polymorphic Rust API | 1–5 | Functional and engine APIs share one implementation, with consistent requests/results. |
| 7 | Serialization and portable state | 1–6 | Versioned snapshots and public data round-trip; exact continuation and profile identity preserved. |
| 8 | Official WASM / JavaScript / TypeScript rolling bindings | 1–7 | Browser and Node.js rolling, rules, math, profiles and snapshots work with native parity. |
| 9 | Exact probability analysis | Stable semantics of 1–8 | Exact finite FDN and 4Faam6 analysis, required infinite-support queries, budgets and official web bindings. Final major functional milestone. |
| 10 | Release validation and packaging | 1–9 | Full v0.1.0 acceptance gates, verified platform matrix, documentation and release packages. |

#### Phase 1 — Deterministic RNG and Universal Dice

Establish the workspace, minimal Cargo features, errors, license policy, CI and versioning. Implement the RNG abstraction, ChaCha8, BYOR, integer/string/raw/entropy seeds, stateless derivation, independent streams and portable snapshot/restore primitives. Freeze unbiased integer sampling and draw order with golden tests. Implement arbitrary-sided dice, custom numeric faces, programmatic weighted/symbolic face mechanisms as applicable, random ranges, exact-ratio chances, selection, weighted selection and shuffling. Include validated dice definitions, checked arithmetic and raw RNG/draw limits. Provide usable explicit-RNG functions and a basic engine interface; compile and smoke-test for WASM from this phase.

#### Phase 2 — FDN language

Implement the lexer, parser, typed expression representation, validation, canonical formatting, description and vocabulary. Deliver base expressions, exact rational arithmetic and precedence, keep/drop, reroll-once and recursive reroll, bounded/unbounded explosions, counting, face bounds, mathematical functions and complete traces in incremental substeps. Include runtime budgets, static termination checks where possible and scripted RNG test cases. Introduce the minimal reusable numerical primitives needed for exact evaluation and `round()` now; do not create provisional floating-point semantics. Keep the AST and evaluator extensible to the restricted profile layer in §17. Define its interfaces early; complete the needed profile operations in phase 4. No production probability solver is required in this phase.

#### Phase 3 — Numerical utilities

Complete the standalone checked exact arithmetic, multiplier/percentage scaling and all four rounding modes in both conventions, with independent minimum-magnitude policy. Reuse the very same primitives used by FDN; no second rounding implementation. Preserve unrounded values until the caller requests quantization. Verify sign, ties, zero, overflow and default 4Faam6 behavior.

#### Phase 4 — FDN-defined 4Faam6

Add the restricted typed rule-profile evaluator described in §17, using existing FDN dice and numerical primitives. Define the built-in 4Faam6 profile declaratively and expose a strongly typed request/result adapter. Implement raw role assignment, natural-critical policy, TD, orientation, advantage cancellation, additive modifiers, independent shifts, configurable combined-shift cap and final tiers. Validate with scripted dice and independently computed exhaustive reference counts over all 1,296 ordered rolls. These tests are not the production probability feature. Manual resolution must consume no RNG. No alternative hard-coded 4Faam6 resolver.

#### Phase 5 — Outcome tables and effect helpers

Implement independently stored and configurable direct/save defaults and generic `OutcomeTable<T>` mappings. Return both one-based tier number and zero-based index. Expose the original inverted effect-tier accessor for compatibility; do not double-invert independently indexed save tables. Use shared scaling and rounding utilities. Finish table validation and detailed result integration. Afsoonera may begin using the combat foundation at this milestone.

#### Phase 6 — Unified polymorphic API

Consolidate the APIs introduced in earlier phases: explicit-RNG functional calls, stateful engine methods, generic roll requests with appropriate typed results, reusable expressions, manual resolution, FDN profiles and outcome tables. Provide ergonomic builders without duplicate semantic logic. Confirm core feature edges and public error contracts. Avoid rewriting earlier working APIs solely for abstraction.

#### Phase 7 — Serialization and portable state

Complete Serde for supported public data, expressions, rule profiles, versioned RNG snapshots, tables, configurations and traces. Verify validated deserialization and exact continuation, including independent streams and custom-profile identity. Keep actual persistence and replay orchestration with the application. Probability result serialization arrives with phase 9.

#### Phase 8 — Official web integration (rolling and resolution)

Complete browser and Node.js WASM bindings, JS/TS declarations, explicit precision-preserving conversions, host entropy, typed requests/results, notation tooling and snapshot interchange. Verify native/WASM golden vectors. This milestone excludes production probability methods, which are bound in phase 9. Do not delay native game integration for web bindings.

#### Phase 9 — Exact probability analysis (last major feature)

Implement exact distributions for universal/custom/weighted dice, then finite FDN expressions and operators: convolution, exact arithmetic, keep/drop, rerolls, counting, face bounds, bounded explosions and supported compositions. Use the same semantic representation and numerical rules. Implement the required unbounded-explosion analytical queries (§16.8) and exact analysis of the 4Faam6 FDN profile (§17), including natural/final tier distributions and expected independent custom numeric outcome tables. Implement computation budgets, cancellation and progress hooks from the beginning of this phase; test error mass, overflow and resource limits. Expose serialization and official web probability bindings and test precision/parity. No silent approximation. Keep this an optional Cargo capability; it remains mandatory for the full public v0.1.0 release.

#### Phase 10 — Release validation and packaging

Complete remaining integration tests, benchmarks, dependency audits, feature/target matrices, documentation, examples, packaging and versioned compatibility records. Public release only after all mandatory functionality passes the gates below and the owner authorizes publication. npm naming and copyright attribution remain reserved release decisions; they do not block earlier implementation.

### 14.2 Internal use versus public release

Use local/workspace or pinned source dependencies for incremental Afsoonera integration. Do not require production exact probability analysis or public packaging before using validated rolling, FDN, numerical or 4Faam6 components. Intermediate milestones are not claims of a complete public v0.1.0. Maintain compatible or explicitly versioned changes while the API evolves.

### 14.3 Acceptance gates

Minimum acceptance checks:

- Functional conformance tests for every approved rule, including boundary cases and stacking/order semantics; exhaustive checks where feasible against independently calculated reference values. Verify FDN profile evaluation, typed 4Faam6 adapters and manual resolution against the same independent reference; ensure all four roles are sampled exactly once per accepted roll.
- Dice sampling range and unbiased mapping tests, including rejection and boundary cases; statistical tests may supplement but cannot replace mathematical correctness.
- Seed derivation and stream independence tests; RNG save/restore continuation tests; BYOR tests with a controlled raw RNG provider.
- All rounding modes/conventions, ties, signs, zero, minimum magnitude and overflow cases.
- Exact distributions normalize to one when appropriate; small exhaustive oracles and 4Faam6 reference comparisons; explicit limit/cancellation/error tests.
- Parser validation and resource-limit tests, including adversarial malformed inputs, programmatic AST construction, checked exact arithmetic, lexical ambiguity, composable modifiers, canonical round trips, recursive-roll safeguards and the FDN reference cases in section 16.
- Identical golden vectors across supported native/WASM targets and compatible feature sets; JS precision and snapshot round trips.
- Default, minimal, full and supported intermediate feature combinations; documentation examples; license audits; native and web performance benchmarks for provisional budgets.
- No claims of completed tests, publication or platform support without evidence.

## 15. Delegated versus reserved decisions

**Delegated:** compatible dependency versions, internal module layout, final API signatures, exact deterministic encodings and algorithm implementation, error type layout, efficient analysis methods, initial budget tuning, build tools and CI implementation. Document these in the repository, keep within approved constraints, and record compatibility-sensitive choices before release.

**Reserved or deferred:** npm naming, registry publication authorization, actual copyright attribution, new functional mechanics or changes to existing 4Faam6 semantics, and any proposed departure from an approved binding requirement. The supplied `4Faam6-Dice-System-v0.1.0.md` is the required implementation input; retain it alongside this document. The generic FDN expansion is specified in section 16; proposed semantics are distinguished from explicit owner requirements. Monte Carlo, extra built-in RNG algorithms, other language bindings, persistence framework and formal `no_std` support are not mandatory v0.1.0 deliverables.

The numeric defaults, candidate dependency list, precise feature names, API examples, workspace layout and CI matrix above are proposals rather than tested implementation facts. Development may begin without further architectural approvals. Ask the owner only when missing functional rules or a material product/compatibility decision prevents a correct implementation.


## 16. FourFaam Dice Notation (FDN v1) — expanded v0.1.0 scope

### 16.1 Purpose and requirement status

Implement a formal, composable domain-specific language (DSL), not a collection of hard-coded sample expressions. The user's expanded scope explicitly moves all eight previously deferred notations into v0.1.0: keep highest, keep lowest, ordinary advantage/disadvantage expressed through selection, exploding dice, rerolls, parenthesized arithmetic, and success counting. The operator vocabulary below consolidates the additional capabilities discussed with the owner. The name **FourFaam Dice Notation (FDN)**, exact token spellings beyond the requested examples, detailed composition semantics, and auxiliary operators are proposed v1 design defaults; document and reconcile them with the functional reference before freezing the contract. Do not treat an unconfirmed extension as an existing 4Faam6 rule.

FDN is independent of the RNG implementation and contains no built-in dependence on 4Faam6. The specialized 4Faam6 ruleset is defined on top of FDN using the restricted rule-profile layer (§17). Version notation, profile schema and mathematical semantics independently of the crate release. The same typed expression model must be available through Rust and the official WASM/JS/TS API. A roll evaluator consumes RNG values; exact analysis uses the same semantics without consuming RNG values. Do not implement separate language-specific dice logic.

### 16.2 Dice syntax

`XdY` means roll X dice, each having Y equally probable faces numbered 1 through Y. `dY` means `1dY`. X and Y are integer parameters, not fixed lists of supported dice. Validate counts, faces, bounds, and budgets; the proposed convention is X >= 1 and Y >= 1, including deterministic `d1`. No silent clamping. Standard signed arithmetic applies outside the dice definition.

| Syntax | Meaning |
|---|---|
| `XdY` | X independent Y-sided dice |
| `dY` | One Y-sided die |
| `Xd%` | X percentile dice, equivalent to `Xd100` |
| `XdF` | X Fudge/Fate dice, each with faces -1, 0, +1 |
| `Xd[a,b,c,...]` | X dice with a nonempty list of equally probable signed integer faces |

Examples: `1d32`, `1d1000`, `10d10`, `d20`, `4dF`, `2d[0,0,1,1,2,3]`. Repeated face values represent multiple equally likely physical faces, not an error or a deduplicated set. Generic symbolic dice and explicit positive integer face weights are recommended programmatic extensions; avoid requiring a string notation for arbitrary symbolic payloads. Numerical modifiers and arithmetic require compatible numeric values; symbolic outcomes must not be silently converted into numbers. Validate weights, total weights and representations, and use unbiased sampling. Preserve face ordering for deterministic selection and mapping.

### 16.3 Reusable operators

Here N is a nonnegative integer where appropriate, C is a condition, and A/B are numeric expressions. All operators are general mechanisms; `2d20kh1` is an example, not a separate implementation of D&D advantage.

| Syntax | Meaning |
|---|---|
| `khN` | Keep highest N active values |
| `klN` | Keep lowest N active values |
| `dhN` | Drop highest N active values |
| `dlN` | Drop lowest N active values |
| `rC` | Recursively reroll a value while it satisfies C |
| `roC` | Reroll a matching value once during this modifier |
| `!` | Recursively explode on the maximum face value of the die definition |
| `!C` | Recursively explode on values satisfying C |
| `!{N}` | Explode on maximum face, with at most N extra rolls per active die entering the modifier |
| `!C{N}` | Conditional bounded explosions |
| `csC` | Count active values satisfying success condition C |
| `cfC` | Count active values satisfying failure condition C (nonnegative count, not subtraction) |
| `miN` | Raise each active value below N to N (N may be signed) |
| `maN` | Lower each active value above N to N (N may be signed) |
| bare comparison C with explicit operator | Shorthand for success count on a dice pool, e.g. `8d10>=7` |

Comparison operators: `=`, `!=`, `>`, `>=`, `<`, `<=`. A condition containing only a signed integer implies equality, so `r1` and `r=1` are equivalent. Selection counts cannot be negative. `kh0`/`kl0` keep no active values; `dh0`/`dl0` drop none. Reject a selection count above the current active pool size rather than silently clamping it (runtime-dependent pool sizes may require runtime validation). A sum or count of an empty active pool is zero.

Examples:

| Expression | Meaning |
|---|---|
| `4d6kh3` | Keep highest three of four d6 |
| `4d6kl3` | Keep lowest three of four d6 |
| `4d6dl1` | Drop lowest one of four d6 |
| `4d6dh1` | Drop highest one of four d6 |
| `2d20kh1` / `2d20kl1` | Ordinary advantage / disadvantage |
| `3d20kh1` / `3d20kl1` | Ordinary double advantage / disadvantage |
| `10d20kh1` | Highest of ten d20 |
| `4d6r1` | Reroll ones recursively |
| `4d6ro1` | Reroll each matching die once |
| `4d6r<=2` | Reroll values <= 2 recursively |
| `4d6ro<=2` | Reroll matching values once |
| `1d6!` | Explode on 6, unlimited mathematical support |
| `4d6!>=5` | Explode on 5 or 6 |
| `1d6!{3}` | At most three additional rolls for the initial die |
| `8d10>=7` / `8d10cs>=7` | Count dice with values >= 7 |
| `8d10cf<=2` | Count dice with values <= 2 |
| `4d6mi2` | Raise each active result below 2 to 2 |
| `4d6ma5` | Lower each active result above 5 to 5 |

These advantage examples describe generic pool operations only. They do not override the separately defined advantage/disadvantage mechanics of 4Faam6.

### 16.4 Composition, evaluation order and detailed roll results

Proposed v1 semantics, to be documented and frozen with the determinism contract:

1. Generate the initial dice pool in index order. Each value has a stable identity and original die definition.
2. Apply modifiers in written left-to-right order to the current active pool. Excluded/replaced values remain in the trace but are not active. Ties in selection use original creation order as a deterministic tie-break; preserve creation order among retained values for later modifiers.
3. Rerolls use the same die definition, replace the active value and retain its history. A once-only reroll does not reapply its own condition to the replacement. Recursive rerolls continue until a nonmatching face is sampled or a resource limit fails.
4. Explosions retain the triggering value and append extra independently rolled values to the active pool; each chain resolves in deterministic creation order before starting the next chain. Subsequent selection/counting sees individual active values, not chain sums. A bound N permits up to N extra rolls per chain, including the last result even if it matches; N=0 means no extra rolls. A bounded explosion is an explicit mechanic, not silent resource truncation. Compound explosions that merge a chain into one value are a separate possible future modifier.
5. `mi`/`ma` change active numeric values without changing original face samples; later conditions inspect current values. `cs`/`cf` reduce the pool to a scalar count and must be the terminal pool modifier; no later pool modifier may follow. If no counting modifier is present, sum active numeric values to obtain the scalar result.
6. Evaluate arithmetic expressions in documented precedence and left-to-right operand order. Each distinct dice occurrence consumes its own random samples. Parsing, validation, canonical formatting and probability analysis do not advance the RNG.

Example: `8d10ro1kh5cs>=7+2` rolls eight d10, rerolls initial ones once, keeps the highest five, counts retained values >= 7, then adds 2. Another example: `4d6ro1kh3+2`, with initial values [1,3,5,6] and replacement 4, retains [4,5,6] and returns 17.

Expose original samples, replacements and explosion lineage, active/dropped state, per-modifier intermediate values, count/sum, arithmetic results and final result as applicable. Record stable trace ordering; avoid unbounded allocations and enforce budgets on trace creation. The detailed result must explain the evaluated mechanics without requiring the consumer to reconstruct them from a final number.

### 16.5 Arithmetic and mathematical functions

| Syntax | Meaning |
|---|---|
| `A+B`, `A-B` | Addition and subtraction |
| `A*B`, `A/B` | Multiplication and division |
| `A%B` | Remainder |
| `-A`, `+A` | Unary signs |
| `(A)` | Grouping |
| `min(A,B)`, `max(A,B)` | Minimum and maximum |
| `clamp(A,B,C)` | Restrict A to inclusive interval [B,C]; reject B > C |
| `abs(A)` | Absolute value |
| `floor(A)`, `ceil(A)`, `trunc(A)` | Explicit directional floor, ceiling, toward-zero truncation |
| `round(A)` | Apply the supplied generic rounding configuration (not implicit 4Faam6 defaults) |

Dice pools and postfix modifiers bind before unary arithmetic; unary arithmetic before `*`, `/`, `%`; those before `+`, `-`. Binary operators in the same precedence group associate left-to-right. All function arguments are evaluated once, left-to-right. Preserve exact rational values for division; no implicit integer division or rounding. Use checked exact rational arithmetic for expression evaluation (a bounded rational implementation with structured overflow errors is acceptable in the default core; arbitrary-precision probability arithmetic remains an optional feature). The probability evaluator must model the same value domain, validity and rounding semantics, not pretend overflowing runtime results are valid. Proposed remainder semantics: `A - trunc(A/B)*B` for exact numeric operands. Division/remainder by zero and invalid clamp bounds are structured errors. Explicit floor/ceil/trunc are pure mathematical operations without the minimum-magnitude rule; `round` applies its configured minimum magnitude. Document a generic default rounding configuration; a proposed default is Half Up, magnitude convention, no minimum magnitude. Exponentiation is optional/deferred unless its semantics and budgets are explicitly accepted. Do not introduce general-purpose scripting, mutable variables, loops, assignments, user code execution or arbitrary branching into scalar FDN v1. The separate declarative profile layer in §17 permits fixed immutable bindings and finite pure decision rules, not a scripting language.

### 16.6 Grammar and disambiguation

Publish a complete versioned grammar and tokenization rules, with examples, invalid inputs and source-position diagnostics. The following EBNF-like skeleton is a proposed starting point, not a substitute for a validated production grammar:

```text
expression      = sum ;
sum             = product, { ("+" | "-"), product } ;
product         = unary, { ("*" | "/" | "%"), unary } ;
unary           = ("+" | "-"), unary | primary ;
primary         = dice_pool | integer | function_call | "(", expression, ")" ;
function_call   = function_name, "(", expression, { ",", expression }, ")" ;
dice_pool       = [uint], "d", faces, { pool_modifier }, [counting] ;
faces           = uint | "%" | "F" | "[", signed_int, { ",", signed_int }, "]" ;
pool_modifier   = selection | reroll | explosion | face_bound ;
selection       = ("kh" | "kl" | "dh" | "dl"), uint ;
reroll          = ("ro" | "r"), condition ;
explosion       = "!", [explosion_cond], ["{", uint, "}"] ;
explosion_cond  = uint | comparison, signed_int | "(", condition, ")" ;
face_bound      = ("mi" | "ma"), signed_int ;
counting        = ("cs" | "cf"), condition | comparison, signed_int ;
condition       = [comparison], signed_int ;
comparison      = "=" | "!=" | ">=" | "<=" | ">" | "<" ;
signed_int      = ["+" | "-"], uint ;
uint            = digit, { digit } ;
integer         = uint ;
```

Use deterministic longest-token recognition for `ro`, `kh`, `>=`, etc., with grammar-aware handling of overlapping tokens. Whitespace may separate tokens but must not split multi-character operators or numbers. A proposed resolution for `!` versus `!=`: bare `!=` denotes success-count comparison, `!5` denotes explode on equality with 5, and `!!=5` denotes explode on non-equality with 5. Do not interpret `!=5` simultaneously as explosion and comparison; explicit `cs!=5` is also valid. After a bare `!`, an immediately following `+`/`-` starts arithmetic, rather than an implicit signed equality condition; use the proposed parenthesized condition for signed explosion equality, e.g. `!(=-1)` or `!(-1)`. Parenthesized conditions are also an explicit alternative for other explosion comparisons. Test these rules together; `!=5` remains bare count, while `!(=5)` is explosion on equality. Percentile `%` is a face token immediately after `d`; `%` elsewhere in a product is remainder. `8d10>=7` is a pool-count operation, not a comparison of its sum. No general scalar comparison language is required. Define case sensitivity, whitespace, numeric representation, function arity and error locations. Dynamic dice counts/sides such as `(2+3)d(6+2)` are not required by the literal-parameter grammar; do not promise them without defining their semantics. Reject trailing tokens and malformed or incompatible combinations.

### 16.7 Public language API and architecture

Provide a lexer/parser and a validated typed AST or equivalent semantic expression representation. Allow programmatic construction of every supported operation. A single semantic contract drives both evaluators; they may use different algorithms but must agree on results and errors. Reuse selection, comparison, sampling, aggregation and rounding primitives rather than hard-coding expressions or duplicating mechanics in language bindings.

Recommended API capabilities (names/signatures are delegated):

| Capability | Purpose |
|---|---|
| Parse | Text to typed expression, reusable without reparsing |
| Validate | Check syntax, types, semantics and static limits without RNG |
| Format | Produce canonical FDN notation, preserving meaning and precedence |
| Describe | Structured operator/AST metadata for explanation and UI |
| Vocabulary | Discover supported tokens, parameters, functions and notation version |
| Evaluate | Roll using explicit RNG or the engine API; return detailed trace |
| Analyze | Exact probability/statistics under computation budgets |

Expose parse/format/validation/description and evaluation through official bindings, including precise large integers and rational interchange. Canonical formatting must round-trip semantic expressions; preserve original input separately if desired. AST construction and deserialization must not bypass validation. An AST or serialized expression must retain the applicable language version (or be enclosed in a versioned data contract).

### 16.8 Runtime budgets and exact probability semantics

Every initial draw, reroll and explosion consumes the shared total-dice/draw budget. Also budget raw RNG calls/rejections, modifier processing, custom face lists, trace storage and intermediate arithmetic as appropriate, so a hostile BYOR or pathological expression cannot evade safeguards. Reject provably nonterminating recursive rerolls or unbounded explosions whose trigger matches every possible face, where determinable; bounded explosions are allowed. Validate invalid combinations before RNG use where possible. On exhausted budgets, return a structured error rather than silently truncating a recursive chain or changing a result. Runtime errors may consume RNG state.

Exact analysis must support finite distributions for ordinary dice, arithmetic, keep/drop, success/failure counting, custom numeric faces, reroll-once, terminating recursive rerolls and bounded explosions, including valid compositions within configured budgets. Recursive rerolls on a fixed finite face set with at least one nonmatching face have a finite conditional distribution; do not enumerate an infinite history to compute the final distribution. Account for runtime-domain errors with a documented analysis policy (e.g., explicit error probability or rejection of expressions with nonzero failure probability); never silently renormalize away failure mass. Analysis of mathematical unbounded rolls is distinct from the finite runtime budget; disclose that distinction and do not represent an exhausted budget as an ordinary dice outcome.

An unbounded exploding die can have infinite support. A complete finite PMF cannot represent it. Support exact analytical queries (individual outcome probability, cumulative probability, expectation, etc.) wherever a correct algorithm is implemented, initially at least the ordinary single positive standard die exploding on its maximum for Y > 1. Its expected value is Y(Y+1)/(2(Y-1)); `1d6!` has expectation 21/5. For infinite or otherwise unsupported exact queries/compositions, return a specific structured error. No implicit approximation, cutoff, loss of tail mass or Monte Carlo fallback. Exact finite distributions and supported infinite-distribution queries must report exact fractions and accurately identify finite/unbounded range properties where known.

### 16.9 Mathematical reference cases

All expected values below are exact. Range denotes minimum and maximum possible successful mathematical outcomes, not a guarantee that every integer between endpoints is attainable. The runtime budget may reject a roll but must not manufacture a successful result. These are additional generic FDN reference vectors, not replacements for the existing 4Faam6 mathematical reference.

| Input | Result range | Expected value |
|---|---|---|
| `1d20` | 1–20 | 21/2 = 10.5 |
| `1d20+5` | 6–25 | 31/2 = 15.5 |
| `2d6` | 2–12 | 7 |
| `2d10+2d4` | 4–28 | 16 |
| `1d100-1d8` | -7–99 | 46 |
| `1d32` | 1–32 | 33/2 = 16.5 |
| `1d1000` | 1–1,000 | 1001/2 = 500.5 |
| `4d6+2d8-3` | 3–37 | 20 |
| `10d10` | 10–100 | 55 |
| `4d6kh3` | 3–18 | 15869/1296 |
| `4d6kl3` | 3–18 | 11347/1296 |
| `2d20kh1` | 1–20 | 553/40 = 13.825 |
| `2d20kl1` | 1–20 | 287/40 = 7.175 |
| `4d6r1` | 8–24 | 16 |
| `4d6ro1` | 4–24 | 47/3 |
| `(2d6+3)*2` | 10–30 | 20 |
| `8d10>=7` | 0–8 | 16/5 = 3.2 |
| `1d6!` | 1–unbounded | 21/5 = 4.2 |
| `1d6!{1}` | 1–12 | 49/12 |
| `4dF` | -4–4 | 0 |
| `1d[0,0,1,1,2,3]` | 0–3 | 7/6 |
| `d%` | 1–100 | 101/2 = 50.5 |

For `1d6!`: P(4)=1/6, P(9)=1/36, P(17)=1/216, P(6)=0. For bounded `1d6!{1}`, a final 6 after an initial 6 is retained, yielding 12. `8d10>=7` has the binomial distribution with n=8, p=2/5. Check small cases by exhaustive enumeration, exact rational calculation, or independently derived formulas. Test compound modifiers with scripted RNG values; test parse/format round trips and precedence, custom face duplicates, negative values, tie order, recursive termination, exact analysis, error paths, budget exhaustion, BYOR, cross-platform vectors, and Rust/WASM parity. Include malformed expressions and lexical ambiguities in parser tests. Avoid claims of full dialect compatibility with other dice systems.

### 16.10 Release scope and delegation

The eight user-requested formerly deferred forms are mandatory for rolling and must not be postponed simply because they involve modifiers. Implement the operator model so all valid parameterized combinations work, not just the examples. The extended vocabulary (drop, once-only reroll, bounded explosions, comparison conditions, shorthand dice, custom faces, per-face bounds, arithmetic functions, and language tooling) is the recommended v0.1.0 expansion discussed with the owner; proposed semantic decisions above should be documented before release. Exact probability support is mandatory for supported finite cases within budgets, with explicit limitations for infinite-support or mathematically unsupported queries. The developer may choose algorithms and API names, but must not quietly remove a requested operator, reinterpret an existing rule, or claim unsupported exact analysis works. If an actual conflict with the authoritative 4Faam6 rules or a material DSL semantic ambiguity arises, resolve it with the owner rather than inventing a rule. Extra scripting, Monte Carlo, additional dialect compatibility, and a general symbolic algebra engine remain out of scope.


## 17. FDN-defined rulesets — standard 4Faam6

### 17.1 Architecture and scope

**Owner requirement:** use FDN to define 4Faam6. Universal Dice is the low-level sampling layer; FDN is the shared mathematical and semantic layer; 4Faam6 is a bundled, versioned rule definition that uses that layer. The normal 4Faam6 Rust/WASM API remains convenient and strongly typed, but it delegates to the FDN definition rather than maintaining its own mathematical algorithm.

```text
RNG abstraction / ChaCha8 / BYOR
    ↓
Universal Dice (validated dice, unbiased sampling, raw values)
    ↓
FDN (typed dice expressions, pool operators, shared numerical primitives)
    ↓
FDN Rule Profiles (named dice roles, immutable inputs, pure decision rules)
    ↓
Bundled 4Faam6 definition → typed Rust and WASM adapters
    ↓
Outcome tables / scaling / game-owned effects
```

Exact probability analysis, implemented last, consumes the same expression/profile definitions and pure semantics rather than reimplementing the standard resolver. Numerical utilities are independently reusable and supply primitives to FDN; the diagram describes dependency flow, not a requirement for every utility call to pass through FDN.

**Implementation interpretation:** existing scalar FDN syntax (e.g. `4d6`, `4d6kh3`) alone cannot express named die roles, matching-face precedence, TD comparison and ordinal shifts while keeping the same four samples. Add a narrow declarative rule-profile representation to FDN. Its typed representation and validated data interchange are required; a separate free-form textual rules scripting language is not. Embedded dice expressions use the actual FDN grammar. The readable profile sketch below illustrates the intended semantic definition, not a promise that the scalar expression parser accepts the sketch verbatim. Developers choose the canonical profile encoding and API names, document them and version them.

### 17.2 Shared profile mechanisms

Profiles are immutable, validated, acyclic definitions with typed inputs, ordered FDN dice expressions, named references to sampled values, pure derived values, finite condition/decision tables and typed outputs. A single sampled value can be referenced repeatedly without consuming RNG. The evaluator must support the reusable operations needed by the bundled profile: fixed pool indexing, checked signed arithmetic, sum, comparison, sign, absolute value, clamp, Boolean conditions, optional values, frequency/matching-value detection, deterministic priority-based maximum selection and finite lookup/decision rules. These are generic operations, not functions that secretly implement all of 4Faam6 in one opaque Rust callback.

- A profile may be constructed through the typed representation and serialized/validated through the official APIs. Validate field types, references, dependency order, ranges, completeness of decision rules and resource limits before evaluation where possible.
- Only declared dice expressions may consume randomness. Evaluate them once in declared order; all subsequent profile derivations are pure. Do not re-roll when reading a binding, selecting an outcome table or recalculating a result.
- Support manual resolution with supplied validated raw dice values through the same pure profile evaluation path. Invalid supplied values are errors; no RNG is required.
- Record the profile identifier/version and appropriate definition identity, input options, raw values and derived outputs. Keep profile evaluation bounded; no loops, arbitrary callbacks, external IO or general scripting. Compile or optimize the validated definition if helpful, but maintain one canonical semantic source and verify equivalence.
- Generic profile support is limited to the mechanisms required here. Other specialized game rulesets or an unrestricted rule authoring language are not additional v0.1.0 deliverables. Applications own abilities, status effects, modifier eligibility and combat state.

### 17.3 Canonical standard profile — semantic definition

Profile identifier: `4faam6`; initial profile version: 1, implementing the standard rules in `4Faam6-Dice-System-v0.1.0.md`. The following declarative pseudonotation describes the required content of the bundled FDN definition. Helpers in this example refer to generic operations defined by the profile layer.

```text
profile 4faam6@1
inputs:
    td: integer (required)
    modifiers: signed integer list = []
    advantage_sources: signed integer list = []
    independent_shifts: signed integer list = []
    natural_criticals: boolean = true
    combined_shift_limit: optional inclusive signed range = unlimited

sample:
    faces = FDN("4d6")          # retain ordered individual values, not just total
    G = faces[0]               # Gold / positive
    W = faces[1]               # White / neutral
    B = faces[2]               # Black / negative
    R = faces[3]               # Red / tie priority

pure derived values:
    raw_total = sum(faces)
    net_modifier = sum(modifiers)
    raw_advantage = sum(advantage_sources)
    net_advantage = clamp(raw_advantage, -2, 2)
    advantage_modifier = 2 * sign(net_advantage)
    advantage_shift = sign(net_advantage) if abs(net_advantage) == 2 else 0
    total_modifier = net_modifier + advantage_modifier
    modified_total = raw_total + total_modifier

    matching_face = unique face with frequency >= 3, or none
    natural_critical = matching_face exists and natural_criticals
    priority = [B, W, G] if R <= 3 else [G, W, B]
    orientation = none if natural_critical else first maximum among priority
    orientation_offset = {B: 0, W: 1, G: 2} when orientation exists

    initial_tier = decision:
        natural_critical and matching_face <= 3 -> 1
        natural_critical and matching_face >= 4 -> 8
        otherwise -> (5 if modified_total >= td else 2) + orientation_offset

    independent_shift = sum(independent_shifts)
    combined_shift = advantage_shift + independent_shift
    limited_shift = clamp_to_optional_range(combined_shift, combined_shift_limit)
    final_roller_tier = clamp(initial_tier + limited_shift, 1, 8)
    tier_index = final_roller_tier - 1
    standard_harmful_effect_tier = 9 - final_roller_tier
    standard_harmful_effect_index = standard_harmful_effect_tier - 1
    final_success = final_roller_tier >= 5
```

Decision cases are ordered, exclusive as written, and evaluate only applicable optional-value operations. The orientation selection compares **face values** of the three eligible roles in the indicated priority order and returns the selected role; Red is never a candidate. All four faces contribute to totals and critical detection. At most one matching face can occur at least three times in four dice. When criticals are disabled, matching faces remain diagnostic and ordinary orientation/TD resolution applies. No implicit default TD is required by standard 4Faam6. An API may offer an explicitly documented convenience value, not impose a universal game difficulty.

**Combined shift limit:** default unlimited preserves the standard rules. Accept a nonnegative symmetric maximum (±N), including zero, or an inclusive asymmetric range containing zero, such as −1…+3. The asymmetric range is a proposed API convenience; it must be validated and must not force a nonzero shift when no shift sources exist. Sum every eligible shift including the double-state shift first, apply this optional limit once, then clamp the final tier once. No intermediate advantage/shift clamping. The fixed five-state advantage cap remains −2…+2 and is not a configurable combined shift limit. Source eligibility and duplicate-stacking restrictions belong to the application. Preserve raw, limited and actually applied shifts (final tier minus initial tier) separately.

### 17.4 Independent outcome tables and numerical application

The standard profile resolves the roller tier; the mapping to effect magnitude or other data is separate. Expose two independently configurable default multiplier tables, stored as exact integer percentages:

| Tier | Index | Outcome | Direct (%) | Saving throw (%) |
|---:|---:|---|---:|---:|
| 1 | 0 | Critical Failure | 30 | 150 |
| 2 | 1 | Negative Failure | 45 | 120 |
| 3 | 2 | Neutral Failure | 60 | 100 |
| 4 | 3 | Positive Failure | 75 | 90 |
| 5 | 4 | Negative Success | 90 | 75 |
| 6 | 5 | Neutral Success | 100 | 60 |
| 7 | 6 | Positive Success | 120 | 45 |
| 8 | 7 | Critical Success | 150 | 30 |

Both tables are indexed by the **final roller tier index**, including when using a custom save table. Neither is required to be the reversal of the other; a developer may independently replace either, including intentional zero multipliers. Default behavior is mathematically identical to the standard harmful-save inversion. Keep the standard inverted effect-tier/index available as a compatibility accessor for ability consequence tables defined from the effect perspective. Never apply inversion again when indexing a roller-perspective save table. Custom tables do not change the roll result or its natural critical status.

Provide generic `OutcomeTable<T>` (eight entries for 4Faam6) and typed outcome enum, one-based tier and zero-based index access. Tables may hold any appropriate caller-defined data, including movement distance or ability consequence descriptors. Pure table lookup consumes no RNG. Numeric analysis of expected values is supported for numeric mappings, not arbitrary payload types. Use shared exact scaling and rounding helpers; do not automatically round every effect or enforce mitigation. Standard 4Faam6 rounding is Half Up, magnitude convention, minimum magnitude 1; genuine zero remains zero. The application decides when rounding is needed and owns effects, mitigation, and status riders.

### 17.5 Detailed result and API

Expose ordered raw dice with roles, TD, ordinary modifier totals and supplied values, advantage source values and uncapped/clamped state, advantage modifier and shift, total modifier, modified total, matching face, critical policy, natural critical event (failure/success/none), orientation (or none), initial tier, independent/combined/limited/applied shifts, final roller tier/index, effective critical-tier result and final success. Provide the compatibility effect-tier accessor described above and table selection/scaling helpers; if an application requests a table lookup, return the selected value without conflating it with the tier. Preserve the raw trace and profile version for replay/diagnostics.

Illustrative API shapes (not fixed signatures):

```rust
let expression = DiceExpression::parse("4d6kh3")?;
let generic = engine.roll(&expression)?;
let result = engine.roll(FourFaam6::new(14)
    .advantage_sources([1, 1, -1])
    .tier_shifts([1])
    .max_tier_shift(2))?;
let multiplier = custom_save_table[result.tier_index()];
let manual = resolve_fourfaam6([4, 3, 2, 3], options)?;
```

The typed adapter loads or refers to the bundled definition, builds validated profile inputs, invokes the common evaluator and maps outputs into ergonomic typed results. It must not independently recalculate the rules. The profile must be discoverable and versioned, and the programmatic profile API must support the same mechanisms. The standard profile can be bundled as validated static data or compiled typed IR for performance; no repeated string parsing per roll is required. WASM uses the identical core semantics.

### 17.6 Verification and later exact analysis

During phase 4, test all 1,296 ordered face tuples using an independent reference oracle or published counts, with natural criticals enabled/disabled, varying TD, modifiers, five advantage states, cancellation and shifts. Test tie-breaking, all three-of-four role combinations, two pairs, cap-before-final-clamp, manual versus scripted RNG and separate natural/effective critical outcomes. Check standard default direct/save mapping, independent custom tables and zero multipliers in phase 5. Verify that raw sampling order G/W/B/R matches scalar FDN `4d6` on identical initial RNG state and sampling configuration. Invalid options that can be validated statically must not consume RNG; runtime failures follow §7.

Representative acceptance cases (TD 14 unless stated):

| Raw G/W/B/R | Options | Initial → final | Key assertion |
|---|---|---|---|
| 4/3/2/3 | Normal | 4 → 4 | Raw total 12; Gold orientation |
| 4/3/2/3 | Advantage | 7 → 7 | +2 to total |
| 4/3/2/3 | Double Advantage | 7 → 8 | +2, not +4; effective CS, not natural |
| 1/4/4/4 | TD 30 | 8 → 8 | Red participates in natural CS |
| 1/4/4/4 | TD 30, criticals disabled | 3 → 3 | Matching face retained; Red=4 gives White priority over Black. |
| 5/2/5/2 | Normal | 5 → 5 | Red prefers Black on tie |
| 5/2/5/4 | Normal | 7 → 7 | Red prefers Gold on tie |
| 1/1/1/2 | Double Advantage | 1 → 2 | Natural CF event retained |
| 4/3/2/3 | Double Advantage, independent shift −1 | 7 → 7 | Shifts cancel; +2 modifier remains |
| 4/3/2/3 | Double Advantage, independent shift +2, cap ±0 | 7 → 7 | Limit applies to combined shift, not the total modifier |
| 4/3/2/3 | Sources +2,+2,−2,−1 | 7 → 7 | Sum before advantage cap; net +1 |

In phase 9, enumerate the same 1,296 ordered raw tuples and invoke the pure profile evaluator to accumulate exact outcome statistics, rather than using the distribution of scalar sums alone (which loses roles and natural critical information). The generic probability engine may use optimized distribution algorithms for other expressions. Custom profile analysis beyond supported finite operations must report explicit unsupported/budget errors. At standard TD 14 without modifiers or shifts, verify counts `[63,181,172,163,218,218,218,63]` and the original reference tables. Independent probability oracles used in tests do not constitute or require the production probability feature.

## 18. Revision notes and implementation handoff

Revision 3 preserves the 12 approved technical decisions, MIT license, official Rust and web release requirements, expanded FDN operators, mathematical reference cases and release gates from revision 2. It updates the sequence (§14), clarifies independently configurable outcome tables and combined shift limiting, and establishes the FDN-based rule profile architecture (§17). The profile representation, illustrative API, asymmetric limit convenience and exact internal implementation are engineering proposals selected to satisfy the owner direction without adding a general-purpose scripting language. All original standard 4Faam6 mechanics remain unchanged by default.

Implementation may start with Phase 1 immediately. Use this document together with `4Faam6-Dice-System-v0.1.0.md`. No further general architecture approval is needed. Ask the owner only for genuine material conflicts or reserved publication/legal details. This is a specification, not evidence of implemented or tested software; dependency versions, registry availability, target support and provisional budgets remain to be verified in development.
