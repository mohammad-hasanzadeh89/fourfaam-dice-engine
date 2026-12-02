# Phase 2 FDN tooling: canonical format, description, and vocabulary

The `expressions` feature exposes three RNG-free language tools alongside `fdn::parse`. Description and vocabulary are allocation-free; canonical formatting deliberately allocates its returned `String` and fallibly reserves output and traversal storage:

```rust,ignore
use fourfaam_dice_engine::fdn::{
    ExpressionLimits, describe, format_canonical, parse_with_limits, vocabulary,
};

let expression = fourfaam_dice_engine::fdn::parse("4d6ro1kh3+2")?;
let canonical = format_canonical(&expression)?;
let description = describe(&expression);
assert_eq!(description.version(), vocabulary().version());

// Canonical output intentionally is not required to fit the convenience
// parser's optional default caps. These are the non-disableable parser limits.
let same_expression = parse_with_limits(&canonical, ExpressionLimits::unlimited())?;
# let _ = same_expression;
```

Formatting, description, parsing, construction, and validation consume no RNG and do not evaluate an expression. The formatter and description APIs are public from `fourfaam_dice_engine::fdn`; they do not depend on `std`.

## Canonical format contract

`format_canonical(&Expression) -> Result<String, FormatError>` emits deterministic FDN v1 text. It traverses the flat AST iteratively, emits child expressions in typed declaration order (binary left then right, function arguments left-to-right), and uses fallibly reserved output/event storage. It never uses recursive formatting, evaluation, or RNG. `FormatError::kind()` distinguishes mandatory parser unrepresentability from allocation failure.

The canonical spelling rules are:

- Direct signed integer nodes use ordinary signed decimal, including the exact `i128::MIN` spelling. An explicit unary node over an integer is kept distinct with grouping, such as `-(12)` or `+(-12)`; it is not normalized into a signed literal.
- A one-die count is omitted (`1d6` canonicalizes to `d6`). `d%`, `dF`, and ordered custom faces remain distinct face forms; duplicate custom values and list order are retained.
- Operators preserve the AST's exact grouping. Parentheses are added wherever precedence or left associativity would otherwise change a child tree. In particular, a right-nested checked arithmetic operation is never reassociated to a left-nested spelling; the latter could overflow at a different intermediate step. Unnecessary grouping around naturally left-associated flat chains is omitted.
- Modifier sequence and all parameters are retained. Reroll/count comparisons use explicit comparison signs. Explosions use `!N` for equality on a nonnegative trigger, `!(-N)` for signed equality, `!!=N` for non-equality, direct comparison spellings such as `!>=-N`, and `{N}` for a bound. Thus `d6!=N` remains a success-count modifier while `d6!!=N` is an explosion on non-equality.
- The output has no cosmetic whitespace and is idempotent: formatting its successfully reparsed result emits identical text.

The default `parse` convenience function applies source-byte, structural-node, scalar-depth, and shared dice policy caps. These ordinary optional caps are deliberately distinct from format representability. Canonical output may exceed those defaults and still round-trip via `parse_with_limits(..., ExpressionLimits::unlimited())`. Successful reparse also assumes normal allocation succeeds.

Optional limits do not disable the parser's hard syntax nesting limit (`HARD_NESTING_LIMIT`, currently 128), source-span `u64` representation, AST node identities, semantic checks, or checked/fallible storage. The formatter measures the nesting its canonical spelling actually requires (including unary syntax and grouping). If a valid programmatically constructed AST has no canonical spelling within the mandatory syntax nesting bound, formatting returns `FormatErrorKind::NotRepresentable { reason: FormatRepresentability::ParserNesting, ... }`; it never returns text the parser cannot accept even with optional caps disabled. A flat left-associated chain can have scalar depth above 128 and still format to a flat parseable chain, while a sufficiently deep right-nested chain requires grouping and returns that structured error. Source offsets beyond the parser's `u64` range likewise have a structured representability error.

The formatter does not promise a source string under the default 4,096-byte cap, does not truncate output, and does not change semantics to meet an opt-in limit. Use an application-selected `ExpressionLimits` policy when reparsing generated text.

## Borrowed structured description

`describe(&Expression) -> ExpressionDescription<'_>` exposes the notation version, root ID, a zero-copy iterator over `DescribedNode`s, direct node lookup, ordered typed children, and the AST's measured [`ValidationReport`](../crates/fourfaam-dice-engine/src/fdn/validate.rs). Measurements include structural-node count, scalar depth, guaranteed minimum logical draws, and a finite maximum logical-draw bound when known. A description borrows the existing immutable arena: it neither builds nor owns a second AST and cannot mutate the expression.

Each described node references its original `ScalarNode`, so UI code can inspect integer values, pool face definitions and written-order modifiers, unary/binary operators, function names and ordered argument IDs without lossy string parsing. `ExpressionDescription::children` (or the free `children` function) returns an allocation-free `TypedChildren` iterator. Every yielded `TypedChild` identifies its `ChildRole` and child `NodeId`; binary children are left then right, unary nodes have their operand, and function arguments are in declared left-to-right order. This semantic order is intentionally independent of arena insertion/index order, which can differ for programmatically built ASTs.

Pool modifiers remain in their stored sequence in `DicePool::modifiers`; custom numeric faces remain in their exact ordered list with duplicates. The description provides static validation facts, not evaluated results or an RNG trace. The evaluator remains the only API that rolls dice.

## Versioned vocabulary

`vocabulary() -> Vocabulary` returns a static, deterministic FDN vocabulary with a version and entries for the integer forms, pool/face syntax, every modifier, comparisons, bare-count shorthand, arithmetic, grouping/punctuation, fixed functions, and ignored ASCII whitespace. Each `VocabularyEntry` provides:

- the canonical lexical token or grammar form and typed category;
- ordered operand-domain descriptors (`u64` unsigned integers, `i128` signed integers, conditions, scalar expressions, face definitions/lists);
- minimum and maximum parameter arity (`None` means unbounded);
- optional scalar precedence (larger values bind more tightly; the v1 tiers are additive 1, multiplicative/remainder 2, unary 3, and primary/pool syntax 4);
- known equivalent source spellings/shorthand aliases and a short explanation;
- `is_contextual()`, which marks tokens whose role depends on placement. Examples are unary/binary `+` and `-`, percentile versus remainder `%`, explosion `!`, comparisons that can be bare pool counters, and delimiters serving more than one grammar form.

Each entry's `operand_cardinalities()` is in the same order as `operands()`. Cardinalities are `Required`, `Optional`, `OneOrMore`, or `ZeroOrMore`; aggregate minimum and maximum arity are derived from these positions, with `None` for an unbounded maximum. For example, `d` has an optional `u64` count followed by a required face definition, so `d6` is represented without the first operand; `!` has an optional condition followed by an independently optional unsigned bound, so `d6!{1}` has no condition and does have the second operand. A custom face list has one repeated signed-integer operand position with `OneOrMore` cardinality, retaining the nonempty list rule. Fixed functions have required positions for each argument. Arity counts semantic operands/parameters, not every punctuation token. Alias text describes equivalent syntax, not a promise that spellings are interchangeable in every lexical context. The table remains static, read-only, ordered, and allocation-free.

## Limits and failure behavior

Formatting can fail because an output/event-stack reservation fails or because a mandatory parser representation boundary makes canonical reparsing impossible. It never silently truncates, changes modifiers, coalesces custom faces, reorders operands, reassociates arithmetic, evaluates, or consumes RNG. Description and vocabulary iteration are borrowed/static and allocation-free. Parser and evaluation budget behavior remains defined by the [AST/grammar](phase-2-fdn-grammar.md), [AST](phase-2-fdn-ast.md), and [evaluation](phase-2-fdn-evaluation.md) contracts.
