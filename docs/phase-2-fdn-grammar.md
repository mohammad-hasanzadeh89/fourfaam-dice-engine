# FDN v1 grammar and parser contract

This document specifies the grammar accepted by the Phase 2 parser. It is a numeric expression language only; it does not add dynamic dice parameters, general scalar comparisons, exponentiation, variables, or scripting constructs. `fdn::parse` uses the safe default limits and `fdn::parse_with_limits` accepts explicit `ExpressionLimits`. Successful parsing returns the existing immutable, validated `fdn::Expression`; parsing and validation do not consume RNG values. The parser constructs the committed typed AST directly and stores no parallel AST. Successful source spans are not retained.

## Grammar

The grammar below describes valid expressions. `uint` is a decimal unsigned integer, `signed_int` is a decimal integer with an optional sign, and quoted words/punctuation are literal tokens. Whitespace may occur between tokens, except for the required adjacency of `d%`.

```ebnf
expression       = sum ;
sum              = product, { ("+" | "-"), product } ;
product          = unary, { ("*" | "/" | "%"), unary } ;
unary            = ("+" | "-"), unary | primary ;
primary          = dice_pool | uint | function_call | "(", expression, ")" ;
function_call    = function_name, "(", expression,
                   { ",", expression }, ")" ;
function_name    = "min" | "max" | "clamp" | "abs" | "floor" | "ceil"
                 | "trunc" | "round" ;

dice_pool       = [uint], "d", faces, { pool_modifier } ;
faces            = uint | "%" | "F" | "[", signed_int,
                   { ",", signed_int }, "]" ;
pool_modifier    = selection | reroll | explosion | face_bound
                 | count_modifier | bare_count ;
selection        = ("kh" | "kl" | "dh" | "dl"), uint ;
reroll           = ("r" | "ro"), condition ;
explosion        = "!", [explosion_condition], ["{", uint, "}"] ;
face_bound       = ("mi" | "ma"), signed_int ;
count_modifier   = ("cs" | "cf"), condition ;
bare_count       = comparison, signed_int ;
explosion_condition
                 = condition | "(", condition, ")" ;
condition        = [comparison], signed_int ;
comparison       = "=" | "!=" | ">" | ">=" | "<" | "<=" ;
signed_int       = ["+" | "-"], uint ;
uint             = digit, { digit } ;
digit            = "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" ;
```

A valid pool has one nonempty face definition, positive initial count and positive side count. A pool may have any ordered sequence of non-counting modifiers and at most one terminal count reducer (`cs`, `cf`, or a bare comparison). The parser also recognizes a count reducer followed by another modifier and routes it through typed AST validation, which rejects the nonterminal reducer with its modifier index and source range. A bare comparison is shorthand for `cs`; no scalar comparison is implied. Selection bounds, terminal reducers, statically provable nontermination, dice limits, builder limits, and function arity are validated by the existing AST contract.

`dY` means one die, and `XdY` means `X` dice. `d%`/`Xd%` are percentile dice, `dF`/`XdF` are Fate dice, and `d[a,b,...]`/`Xd[a,b,...]` use the signed face values in precisely their written order; duplicates are retained as distinct equally likely physical faces. `d1` is valid. Selection counts and bounded-explosion values are unsigned, allow zero, and must fit `u64`. Counts and standard sides must fit `u64`; the AST then validates positive values and configured dice limits. Integer expressions, face entries, condition operands, and `mi`/`ma` bounds use signed `i128` values. The spelling `-170141183460469231731687303715884105728` denotes `i128::MIN`; the corresponding positive magnitude is out of signed range. Decimal digits have no separators, decimal point, or base prefix.

## Precedence and associativity

From tightest to loosest: dice pools and all postfix pool modifiers; unary `+`/`-`; `*`, `/`, `%`; then `+`, `-`. Binary operators at each level associate left-to-right, so `a-b-c` means `(a-b)-c`. Parentheses group scalar arithmetic. Function calls bind as primary expressions; each function has fixed arity: `min`/`max` take two arguments, `clamp` takes three, and `abs`, `floor`, `ceil`, `trunc`, and `round` each take one.

`%` is a percentile face marker only when it is the immediately adjacent character after the pool's `d` (`d%`). In every other product-expression position it is the remainder operator. Remainder follows the technical v3 toward-zero quotient convention. Whitespace cannot split a multi-character token or decimal number.

## Tokenization and disambiguation

- Keywords, function names, and the die marker are ASCII and case-sensitive: lowercase `d`, pool modifiers, and function names; uppercase `F` for Fate. `D`, `f`, `MIN`, and other case variants are not aliases.
- The lexer recognizes the longest known pool/function word at the current position (`ro` before `r`, and `kh`, `kl`, `dh`, `dl`, `cs`, `cf`, `mi`, `ma` as indivisible keywords). Thus compact forms such as `dFcs>=1` tokenize as `d`, `F`, `cs`, `>=`, `1`; `4d6ro1kh3` is also valid.
- Comparison operators are longest-token: `>=`, `<=`, and `!=` are single tokens. A separated `> =` is not `>=`.
- `!=N` after a dice pool is a bare success-count condition (`cs!=N`); it is not an explosion. `!N` after a pool is an equality explosion. `!!=N` tokenizes as explosion `!` followed by the `!=N` explosion condition, meaning explode on non-equality. For clarity `!(=N)` is also accepted.
- A bare `!` has the die definition's maximum as its trigger. A following `+` or `-` begins arithmetic, not an implicit signed explosion equality. Thus `d6!+2` is an unbounded maximum explosion followed by addition of 2, and `d6!-2` is that explosion followed by subtraction of 2. Use `!(-2)` or `!(=-2)` for signed equality explosion conditions; `!>=-2` is an explicit signed comparison condition.
- A condition with only an integer means equality: `r1` equals `r=1`. Reroll `r` is recursive; `ro` is once-only. `cs` counts successes, `cf` counts failures. Bare `>=N`, `!=N`, etc. on a pool are success-count modifiers.
- For a scalar integer, a leading sign is normalized into the signed integer node (including either sign separated from its digits by whitespace). A sign applied to a pool, function call, or parenthesized expression remains a unary node. Dice counts/sides are not signed literals: `-2d6` means unary minus applied to `2d6`; `0d6` is rejected.

Only ASCII whitespace bytes (space, tab, line feed, carriage return, form feed, vertical tab) are ignored. Whitespace may separate grammar tokens, for example `2 d 6 kh 1`; it cannot split digits or a multi-character operator and cannot occur between `d` and `%`. The input is a Rust UTF-8 string, but non-ASCII characters are not identifiers/whitespace and produce an unexpected-character error. There are no comments, quoting, decimal literals, implicit multiplication, or escape forms.

## Exclusions and representative invalid inputs

The following are intentionally not v1 syntax: `(2+3)d6` (dynamic count), `d(2+3)` (dynamic faces), `2d6==3` (unsupported comparison token), `1.5`, `2^3`, `min(1)` (wrong arity), `d[]` (empty custom faces), and `2d6r` (missing reroll condition). `2d6kh(1)` is invalid because selection operands are literal unsigned counts. A reducer followed by another pool modifier is rejected by AST semantic validation. Trailing tokens are rejected rather than ignored.

## Resource and stack safety

The UTF-8 source-byte limit is checked before lexing. The lexer streams directly from the source with at most two lookahead tokens; it does not build a token vector or allocate a digit/identifier buffer. Modifier, face, function-argument, parser-frame, operator, and value scratch growth is fallible, and pool face/modifier growth is checked against structural/dice caps as it is accumulated. The builder remains the authority for typed-node, scalar-depth, aggregate work/draw, and semantic validation.

`ExpressionLimits::max_depth` is checked for parser syntax nesting and independently for resulting scalar AST depth. Parenthesis/function/unary grammar nesting has the hard `HARD_NESTING_LIMIT` of 128 even when all optional policy caps are disabled. The parser uses explicit fallible frame and operator stacks rather than Rust recursion for input-controlled expression nesting; flat binary chains are also parsed iteratively, and AST validation/drop are iterative. Disabling optional caps therefore cannot expose unbounded parser recursion or stack growth. Representational and checked-allocation failures remain errors.

## Diagnostics and public API

`fdn::parse(source)` uses safe defaults. `fdn::parse_with_limits(source, limits)` configures source, node, depth and Phase 1 dice caps. Both return `Result<Expression, ParseError>`. `ParseError::kind()` returns a stable machine-readable lexical/syntax/arity/AST/resource category; `ParseError::span()` returns a half-open `SourceSpan` in UTF-8 **byte** offsets, not character or UTF-16 indices. A lexical bad Unicode scalar spans all of its encoded bytes. Missing-token diagnostics use an empty span at the end/current byte position; semantic resource failures point at the relevant count, side, face, modifier, pool, or expression range. Source-limit diagnostics cover the whole input, and that check precedes all lexer work.

The FDN AST, `ExpressionBuilder`, and `ExpressionLimits` remain the common semantic contract. Parser normalization aliases are: omitted dice count to `1`, `%`/`F` to the corresponding typed face variant, a condition's omitted comparator to equality, signed integer spellings to an `i128` literal, and bare pool comparisons to `CountSuccess`. Modifier ordering and custom-face ordering are preserved exactly. This parser does not format or retain successful source text/spans.
