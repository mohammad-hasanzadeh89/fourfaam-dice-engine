# 4Faam6 (4F6) — Standalone Dice System

**Source version: 4Faam v0.1.0 | 1 December 2026 | Dice-only reference**

*Four dice. Countless worlds.*

This standalone extract contains the 4Faam6 dice foundation (sections 1–9 of the 4Faam v0.1.0 specification), including the five-state advantage/disadvantage mechanic, recommended Target Difficulty (TD) scale, outcome multipliers, rounding, effect application, probability reference and resolver pseudocode. It requires no optional 4Faam modules, attributes, skills, proficiency, progression or character-building mechanics. If ordinary additive modifiers are not used in the game, set `eligible_modifiers=[]` (net modifier = 0). If independent tier shifts are not used, set `allowed_other_shift=0`; double advantage and double disadvantage still shift the tier as specified.

## 1. Design philosophy (4Faam6)

Skill determines the direction; luck determines the magnitude. A valid damaging or healing ability should produce useful numerical progress even at the lowest outcome tier. Critical successes and failures should be exciting without routinely invalidating a player's decisions. The dice determine an outcome; the effect system determines what it means. Numerical scaling is universal, while additional tactical consequences are ability-specific.

## 2. Dice and their roles

Roll four distinguishable, independent, fair six-sided dice.

| Working color | Symbol | Role |
| --- | --- | --- |
| Gold | G | Positive orientation |
| White | W | Neutral orientation |
| Black | B | Negative orientation |
| Red | R | Tie-breaking orientation priority |

All **four dice** contribute to the sum and critical detection. Only Gold, White and Black compete to determine normal orientation; Red resolves ties among them. Colors can change, but the roles must remain distinguishable. Symbols or labels should accompany colors for accessibility. A physical alternative is two differently colored dice rolled twice, with four roles assigned unambiguously before rolling; the values must be independent and recorded in their assigned roles.

## 3. Resolution

### 3.1. Criticals

When natural criticals are enabled, if at least three of the four dice show the same face, that face determines the critical outcome:

- Three or four identical 1s, 2s or 3s: Critical Failure.
- Three or four identical 4s, 5s or 6s: Critical Success.

Any combination of the four roles qualifies; Red is not excluded. A roll of G1, W4, B4, R4 is Critical Success (sum 13). Four identical dice count as a single critical, not several. Two pairs do not trigger a critical.

**Critical precedence:** When enabled, natural critical outcomes override TD, all additive modifiers (including the advantage/disadvantage modifier) and orientation unconditionally. The tier shift from double advantage or double disadvantage, and any optional independent outcome-tier shifts, apply afterward as described in §5. Natural critical detection remains based exclusively on the unmodified die faces.

#### Skill checks: natural criticals disabled

A Skill Check uses the same resolver with natural critical overrides disabled, even when the Skills module is not installed. Matching faces are treated like any other roll; the TD and orientation determine the initial tier (2–7). All eight final tiers remain available through the normal tier-shift rules. Do not restrict shifts to a success or failure band. Training-effectiveness rolls are not Skill Checks and may use natural criticals. Non-skill rolls default to natural criticals enabled; a game may disable them for its own roll contexts.

A natural matching-face pattern may be retained for diagnostics, but it does not count as a natural critical event when disabled. In particular, distinguish `matching_face`, `natural_critical`, `initial_tier` and `final_roller_tier`.

### 3.2. Normal success and failure

For rolls without an active natural critical override, sum all four dice and apply eligible roll modifiers. A modified total greater than or equal to the Target Difficulty (TD) succeeds; otherwise it fails.

```text
raw_total = G + W + B + R
net_modifier = sum(eligible_modifiers)
net_advantage = clamp(sum(eligible_advantage_sources), -2, 2)
advantage_modifier = 2 × sign(net_advantage)
total_modifier = net_modifier + advantage_modifier
modified_total = raw_total + total_modifier
success = modified_total >= TD
```

The raw sum has range 4–24, mean 14 and a symmetric discrete bell-shaped distribution. The modified total may fall outside that range; the original die faces do not change. With no applicable ordinary modifiers, the net modifier is zero; with no net advantage or disadvantage, the advantage modifier is zero.

#### Roll modifiers

A roll modifier is a signed numerical adjustment to the raw total. Positive modifiers increase the total, and negative modifiers decrease it. Modifiers may originate from different sources, such as attributes, abilities, equipment, conditions, terrain or situational circumstances, where an implementation defines those sources.

- Add all eligible signed modifiers to obtain the net modifier. For example, +2 from one source and −1 from another yield a net modifier of +1.
- Modifiers affect the normal success/failure comparison only. They do not change die faces, orientation, tie-breaking priority or natural critical detection.
- Modifiers are optional to use: an implementation may use none without altering the resolution system.
- No maximum or minimum ordinary numerical modifier value is established in this version. The separate advantage/disadvantage mechanic has a fixed cap (§3.5), which does not cap ordinary modifiers. Whether to impose limits, what those limits are, and whether they apply per source, to positive and negative totals separately, or to the net total remain open design decisions.
- Eligibility, repeated modifiers from the same source, stacking restrictions and any future cap application order are not yet specified. Distinct eligible sources contribute to the sum; no implicit stacking cap is imposed.

Example: G4/W3/B2/R3 gives a raw total of 12 and Positive orientation (Gold is highest). Against TD 14, it is normally a Positive Failure. With eligible modifiers of +3 and −1, the modified total becomes 14 and the outcome becomes Positive Success. The same modifiers would not change a naturally rolled critical outcome.

An additive roll modifier is distinct from an outcome-tier shift (§5) and from an ability's base amount or numerical multiplier (§4). These operate at different stages of resolution.

#### Recommended Target Difficulty scale (reference)

| TD | Name |
| ---: | --- |
| 8 | Trivial |
| 10 | Very Easy |
| 12 | Easy |
| 14 | Standard |
| 16 | Challenging |
| 18 | Difficult |
| 20 | Epic |
| 22 | Legendary |
| 24 | Mythic |
| 27 | Extraordinary / Near-Impossible |
| 30 | Practically Impossible |

TD 12–20 is the ordinary reference range. TD above 24 is primarily intended for checks without natural critical overrides. Names are provisional recommendations; games may use any TD. A natural Critical Success can bypass any TD. Even without natural criticals, a tier shift can cross the failure/success boundary, so high TD is not an absolute prohibition. An action that is impossible under the game's rules is not eligible for a roll. The highest unmodified total is 24; totals 23 and 24 necessarily match at least three faces, so the highest total without a matching-face critical pattern is 22.

### 3.3. Normal orientation

Find the highest face among G, W and B. If one die alone is highest, its role determines orientation. Otherwise choose among the tied highest dice by Red's face:

| Red face | Priority among tied dice |
| --- | --- |
| 1–3 | Black > White > Gold (lower orientation wins) |
| 4–6 | Gold > White > Black (higher orientation wins) |

Do not choose the numerically lowest die or treat Red as an orientation candidate. For example, G5/W2/B5/R2 is Negative Success at TD 14 (sum 14); G5/W2/B5/R5 is Critical Success because three dice show 5, so tie-breaking is not reached. G5/W2/B5/R4 is Positive Success at TD 14 (sum 16).

### 3.4. Eight ordered outcome tiers

Tier indices are ordinal identifiers, not additive numerical effect values.

| Tier | Roller outcome        | Beneficial/attack multiplier | Harmful incoming multiplier when roller is defending |
| ---: | --------------------- | ---------------------------: | ---------------------------------------------------: |
|    1 | Critical Failure (CF) |                        0.30x |                                                1.50x |
|    2 | Negative Failure (NF) |                        0.45x |                                                1.20x |
|    3 | Neutral Failure (NeF) |                        0.60x |                                                1.00x |
|    4 | Positive Failure (PF) |                        0.75x |                                                0.90x |
|    5 | Negative Success (NS) |                        0.90x |                                                0.75x |
|    6 | Neutral Success (NeS) |                        1.00x |                                                0.60x |
|    7 | Positive Success (PS) |                        1.20x |                                                0.45x |
|    8 | Critical Success (CS) |                        1.50x |                                                0.30x |

The abbreviations are suggested to avoid the ambiguous use of NS/NF for both neutral and negative. The shared multiplier values are the current starting balance, not empirically validated. The mathematical mapping is identical for all rolled numerical effects; ability-specific tables define additional consequences, not bespoke multiplier curves.

### 3.5. Advantage and disadvantage

Advantage and disadvantage represent favorable and unfavorable circumstances from the roller's perspective. They are separate from ordinary signed numerical modifiers. An implementation may define eligible sources such as abilities, equipment, conditions, terrain or other situational circumstances, or use no advantage sources at all.

Each eligible source contributes a signed integer number of advantage levels: positive for advantage, negative for disadvantage. Sum all eligible contributions, allowing opposing contributions to cancel, then clamp the resulting net level to the inclusive range −2 to +2. There are exactly five resolved advantage states:

| Net advantage | State | Additive roll modifier | Outcome-tier shift |
| ---: | --- | ---: | ---: |
| −2 | Double Disadvantage | −2 | −1 |
| −1 | Disadvantage | −2 | 0 |
| 0 | Normal | 0 | 0 |
| +1 | Advantage | +2 | 0 |
| +2 | Double Advantage | +2 | +1 |

```text
raw_advantage = sum(eligible_advantage_sources)
net_advantage = clamp(raw_advantage, -2, 2)
advantage_modifier = 2 × sign(net_advantage)
advantage_tier_shift = sign(net_advantage) if abs(net_advantage) == 2 else 0
```

`sign(0) = 0`. The raw sum can exceed the range, but the resolved state cannot. There is no triple advantage, triple disadvantage or higher variation. Double advantage retains the +2 modifier and adds a one-tier increase; double disadvantage retains the −2 modifier and adds a one-tier decrease. The numerical modifier does not double to ±4.

**Cancellation and stacking:** Apply the cap only after all eligible sources have been summed. Do not clamp individual contributions, running totals, or positive and negative subtotals separately. Excess contributions can offset opposing sources, even though they cannot produce a state beyond double advantage or double disadvantage. Eligibility and repeated contributions from the same source remain game-specific.

Examples:

| Eligible contributions | Raw sum | Net advantage | Resolved state |
| --- | ---: | ---: | --- |
| +1, +1, −1 | +1 | +1 | Advantage |
| +2, −2 | 0 | 0 | Normal |
| +2, +2, −1 | +3 | +2 | Double Advantage |
| +2, +2, −2, −1 | +1 | +1 | Advantage |
| −2, −2, +1 | −3 | −2 | Double Disadvantage |

Add the advantage modifier to the ordinary net modifier before comparing the modified total with TD. It does not change die faces, orientation, tie-breaking or natural critical detection. Apply the advantage-tier shift after initial outcome resolution, including natural critical outcomes, and before save inversion (§5).

For example, G4/W3/B2/R3 at TD 14 with no ordinary modifiers has a raw total of 12 and Positive Failure (tier 4). Advantage raises the total to 14 and yields Positive Success (tier 7). Double Advantage also raises the total to 14, then increases the resulting tier by one to Critical Success (tier 8). This last result is an effective critical-tier result, not a naturally rolled critical.

## 4. Applying an outcome

### 4.1. Base effect and scaling

```text
unrounded_amount = base_amount × multiplier[effect_tier]
```

`base_amount` is supplied by the game or ability. It may be a fixed value, a level-derived power, a floor-derived enemy power, or another appropriate quantity. It need not equal raw level; nonlinear progression can be calculated first. Different components of an ability can have different base amounts. The resolver does not need to know how progression is calculated.

Before rounding and other effect-layer adjustments, a final Critical Failure yields 30% of the base amount; a final Critical Success yields 150%. A failed roll is not automatically a miss or a wasted heal. Actual HP changes may still be zero because of full HP, absorption, immunity, or a genuinely invalid/unavailable target; these are effect-layer rules rather than dice failures.

#### Rounding and minimum positive effect

Use **round half up** for all nonnegative numerical effect magnitudes that require integer results. A fractional part below 0.5 rounds down; a fractional part of 0.5 or greater rounds up. Effect direction (damage versus healing, for example) is represented separately from its nonnegative magnitude.

- Perform all applicable calculations for a numerical effect without rounding intermediate values; round once when the integer effect amount is required.
- If the calculated magnitude is positive but rounding would produce zero, use a minimum integer effect of 1.
- If the calculated magnitude is zero, the result remains zero. The minimum does not revive an effect eliminated by immunity, mitigation, absorption, target invalidity or other effect-layer rules.
- The minimum is a protection against rounding alone, not guaranteed HP loss or recovery. Actual damage or healing can still be zero because of defenses, full HP or other applicable rules.
- Effects that intentionally retain fractional values do not require integer rounding.

```text
round_effect(amount):
    assert amount >= 0
    if amount == 0:
        return 0
    return max(1, floor(amount + 0.5))
```

| Calculated magnitude | Final integer magnitude |
| ---: | ---: |
| 0.00 | 0 |
| 0.30 | 1 |
| 0.45 | 1 |
| 1.49 | 1 |
| 1.50 | 2 |
| 2.49 | 2 |
| 2.50 | 3 |
| 3.75 | 4 |

For example, base damage 1 at Critical Failure produces 0.30 before rounding and therefore 1 intended integer damage, subject to defenses and other effect-layer rules. Base damage 10 at Positive Failure produces 7.50 and therefore 8 damage before any subsequent effect-layer adjustments.

**Open per game:** caps, overflow, the exact damage/healing mitigation order, and the stage at which an integer amount is required. Once that stage is defined, avoid intermediate rounding or applying the minimum repeatedly. An implementation must not reapply the minimum to override a legitimate zero from the effect layer.

### 4.2. Attack rolls and saving throws

- An attack roll is made by the attacker. Its resolved tier directly selects the attacking effect's multiplier and additional consequences.
- A harmful saving throw is made by the defender. Invert the final roller tier before looking up the harmful effect: `effect_tier = 9 - roller_tier`.
- A beneficial or self-cast roll uses the roller tier directly.

For a defender's Critical Success, incoming damage is 30% of base; Critical Failure means 150%. The same inversion selects the ability's additional harmful consequences, so a defender's best result accesses the mildest row, not the strongest one. If an ability defines its table explicitly from the defender's perspective, do not invert a second time.

Every attack instance resolves independently, even if several attacks hit the same target. Every target of a multi-target attack receives its own attack roll; every target of an AoE saving-throw effect makes a separate saving throw. A single cast can therefore produce different outcomes on different targets. Do not roll once for an entire AoE and copy that result to every creature.

### 4.3. Additional ability consequences

Each rolled ability can have an eight-row outcome table (or a reference to an empty/default table). Each row can define zero, one or several additional effects. Possible effect types include conditions/statuses, pushing, pulling, sliding, terrain changes, resource changes and self-effects. These are possibilities, not a required global status catalogue. The table can define consequences for lower as well as higher tiers. The duration, intensity, eligibility and movement distance of an additional effect are specified by that row and the game rules; do not apply the universal multiplier to them automatically.

Illustrative table only (not approved ability balance):

| Effect tier | Universal damage multiplier | Additional effects of a hypothetical impact attack |
| ---: | ---: | --- |
| 1 | 0.30 | None |
| 2 | 0.45 | None |
| 3 | 0.60 | None |
| 4 | 0.75 | None |
| 5 | 0.90 | Push 1 space |
| 6 | 1.00 | Push 1 space |
| 7 | 1.20 | Push 2 spaces |
| 8 | 1.50 | Push 2 spaces; apply a condition for 1 round |

Design rows so the consequences make intuitive sense and avoid devastating critical penalties or unavoidable control chains. Effects like stun can be much more valuable than an extra damage multiplier.

### 4.4. Numerical rolls versus deterministic effects

Roll for damage, healing, temporary HP, wall HP and flat damage reduction. For persistent numerical effects, roll at creation/activation, then retain the resolved strength for the effect's lifetime; no fresh roll each tick or each absorbed hit. An attack or save on a subsequent separate attack remains independent as usual.

Accuracy changes, movement cost, range, coverage, duration, movement/action allowances, invisibility, resource costs and similar tactical parameters are deterministic unless explicitly defined as an outcome-dependent extra. This does not prohibit conditional status riders; it avoids unnecessary separate rolls for each tactical parameter. Game-specific items and hazards may have explicit deterministic rules.

When a persistent effect is shared by multiple objects, a game may explicitly assign one roll to the creation batch. This is distinct from individually rolled attacks or saving throws.

## 5. Outcome-tier shifts

Double advantage and double disadvantage supply a fixed +1 or −1 shift respectively (§3.5). A game may also introduce independent features that shift the resolved ordinal tier before applying its multiplier and additional effects. Such additional shifts are optional; they do not increase the advantage state beyond the five-state cap.

Resolve the initial outcome first, including natural critical precedence. Sum the advantage-tier shift and any allowed independent tier shifts, apply the combined shift from the roller's perspective, and clamp the final roller tier to 1–8 once. Apply harmful saving-throw inversion afterward (§4.2).

```text
roller_tier = clamp(initial_tier + advantage_tier_shift + allowed_other_shift, 1, 8)
effect_tier = 9 - roller_tier if harmful_save else roller_tier
```

Tier shifts apply even to initial natural critical outcomes. With double advantage and no other shift, a natural Critical Failure (tier 1) becomes Negative Failure (tier 2); a Positive Success (tier 7) becomes Critical Success (tier 8). With double disadvantage, a natural Critical Success (tier 8) becomes Positive Success (tier 7); a Negative Failure (tier 2) becomes Critical Failure (tier 1). Shifts beyond the endpoints are clamped.

A shift into a critical tier is an effective critical-tier result, distinct from a naturally rolled critical. The raw natural critical event is retained even if its final tier changes. The final effect tier determines the multiplier and the ability-specific additional consequences; natural-critical-only triggers, if needed, must be defined explicitly. No extra critical effects are implied beyond the final row.

The availability, direction, magnitude, eligibility, stacking and any caps for independent tier shifts remain implementation-specific. The advantage/disadvantage shift itself is always limited to −1, 0 or +1.

## 6. Exact probability reference

The following figures are calculated by exhaustive enumeration of all 6^4 = 1,296 equally likely ordered rolls. The baseline uses the rules in §§2–3, natural critical precedence, no modifiers, no advantage sources and no tier shifts. The advantage reference below varies only the advantage state. These are mathematical probabilities, not gameplay balance measurements. Expected multipliers are before rounding, minimum integer effects, mitigation or additional consequences.

- Critical Failure: 63/1,296 = 4.8611%.
- Critical Success: 63/1,296 = 4.8611%.
- Either critical: 126/1,296 = 9.7222%.
- Each particular tripled face has 4 × 5 + 1 = 21 outcomes (exactly three matching, plus all four matching).

At TD 14:

| Outcome | Count | Probability |
| --- | ---: | ---: |
| Critical Failure | 63 | 4.86% |
| Negative Failure | 181 | 13.97% |
| Neutral Failure | 172 | 13.27% |
| Positive Failure | 163 | 12.58% |
| Negative Success | 218 | 16.82% |
| Neutral Success | 218 | 16.82% |
| Positive Success | 218 | 16.82% |
| Critical Success | 63 | 4.86% |
| **Total** | **1,296** | **100%** |

Success (tiers 5–8) = 717/1,296 = **55.32%**. Failure = 579/1,296 = 44.68%. With the current multiplier curve the expected unmitigated direct/beneficial effect is **0.845756x** at TD 14, not 1.0x; 1.0x is the Neutral Success reference, not the mean. The corresponding expected incoming multiplier on a save is 0.803781x (see calculation method below; values depend on TD). Balance base powers against the actual average and spread, not only the success rate.

| TD | CF | Neg F | Neu F | Pos F | Neg S | Neu S | Pos S | CS | Success |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 12 | 63 | 93 | 88 | 83 | 306 | 302 | 298 | 63 | 74.77% |
| 14 | 63 | 181 | 172 | 163 | 218 | 218 | 218 | 63 | 55.32% |
| 15 | 63 | 230 | 218 | 206 | 169 | 172 | 175 | 63 | 44.68% |
| 16 | 63 | 276 | 262 | 248 | 123 | 128 | 133 | 63 | 34.49% |
| 18 | 63 | 350 | 334 | 318 | 49 | 56 | 63 | 63 | 17.82% |
| 20 | 63 | 388 | 374 | 360 | 11 | 16 | 21 | 63 | 8.56% |

The sum distribution is symmetric, and the tie-breaker selects lower or higher orientation priority with equal unconditional probability. It does **not** make all three orientations exactly equiprobable. Before critical overrides, the orientation counts would be Positive 438, Neutral 420, Negative 438. Among the 1,170 non-critical rolls they are Positive 381 (32.56%), Neutral 390 (33.33%), Negative 399 (34.10%). TD and orientation are not independent because Red affects both the sum and tie-breaking. This small asymmetry is a property of the specified mechanic, not a proposed rule change.

For a fixed net modifier `m`, the probability distribution is identical to the unmodified distribution at effective TD `TD − m`, because natural criticals and orientation still depend only on the raw faces. The tables above therefore also provide reference probabilities for constant modifiers. For example, a +2 net modifier against TD 14 uses the TD 12 row. These tables assume no outcome-tier shifts.

### 6.1. Advantage and disadvantage reference

At TD 14 with no ordinary modifiers and no independent tier shifts, the exact final roller-tier counts are:

| Net advantage | CF | Neg F | Neu F | Pos F | Neg S | Neu S | Pos S | CS |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| −2 | 339 | 262 | 248 | 123 | 128 | 133 | 63 | 0 |
| −1 | 63 | 276 | 262 | 248 | 123 | 128 | 133 | 63 |
| 0 | 63 | 181 | 172 | 163 | 218 | 218 | 218 | 63 |
| +1 | 63 | 93 | 88 | 83 | 306 | 302 | 298 | 63 |
| +2 | 0 | 63 | 93 | 88 | 83 | 306 | 302 | 361 |

Each row totals 1,296. Success is defined by the final roller tier being 5–8.

| Net advantage | Success | Final CF | Final CS | Expected direct multiplier | Expected incoming multiplier on save |
| ---: | ---: | ---: | ---: | ---: | ---: |
| −2 | 25.00% | 26.16% | 0.00% | 0.605285x | 1.069252x |
| −1 | 34.49% | 4.86% | 4.86% | 0.755478x | 0.894059x |
| 0 | 55.32% | 4.86% | 4.86% | 0.845756x | 0.803781x |
| +1 | 74.77% | 4.86% | 4.86% | 0.930015x | 0.719522x |
| +2 | 81.17% | 0.00% | 27.85% | 1.107060x | 0.569329x |

The natural critical failure and success probabilities remain 4.8611% each in every state. The final critical-tier probabilities change only when tier shifts are applied. In isolation, advantage cannot guarantee success: even double advantage leaves a naturally rolled Critical Failure at tier 2. Likewise, double disadvantage leaves a naturally rolled Critical Success at tier 7. Independent optional tier shifts can change these properties.

At TD 14, relative to a normal roll, ordinary advantage increases the expected direct multiplier by approximately 10.0%; double advantage increases it by 30.9%. Ordinary disadvantage reduces it by 10.7%; double disadvantage reduces it by 28.4%. These are unrounded numerical expectations; actual balance also depends on integer base amounts and ability-specific consequences, particularly those attached to critical tiers.

### 6.2. Recommended TDs: natural criticals disabled

Exact enumeration of all 1,296 ordered rolls. No advantage or tier shifts; columns are net additive modifiers. Success means the modified total meets TD.

| TD | −5 | −2 | 0 | +2 | +3 | +4 | +5 | +7 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 66.44% | 90.28% | 97.30% | 99.61% | 99.92% | 100.00% | 100.00% | 100.00% |
| 10 | 44.37% | 76.08% | 90.28% | 97.30% | 98.84% | 99.61% | 99.92% | 100.00% |
| 12 | 23.92% | 55.63% | 76.08% | 90.28% | 94.60% | 97.30% | 98.84% | 99.92% |
| 14 | 9.72% | 33.56% | 55.63% | 76.08% | 84.10% | 90.28% | 94.60% | 98.84% |
| 16 | 2.70% | 15.90% | 33.56% | 55.63% | 66.44% | 76.08% | 84.10% | 94.60% |
| 18 | 0.39% | 5.40% | 15.90% | 33.56% | 44.37% | 55.63% | 66.44% | 84.10% |
| 20 | 0.00% | 1.16% | 5.40% | 15.90% | 23.92% | 33.56% | 44.37% | 66.44% |
| 22 | 0.00% | 0.08% | 1.16% | 5.40% | 9.72% | 15.90% | 23.92% | 44.37% |
| 24 | 0.00% | 0.00% | 0.08% | 1.16% | 2.70% | 5.40% | 9.72% | 23.92% |
| 27 | 0.00% | 0.00% | 0.00% | 0.00% | 0.08% | 0.39% | 1.16% | 5.40% |
| 30 | 0.00% | 0.00% | 0.00% | 0.00% | 0.00% | 0.00% | 0.00% | 0.39% |

At TD 14, with natural criticals disabled and no ordinary modifiers:

| Advantage | CF | NF | NeF | PF | NS | NeS | PS | CS | Final success |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| -2 | 306 | 280 | 275 | 132 | 140 | 163 | 0 | 0 | 23.38% |
| -1 | 0 | 306 | 280 | 275 | 132 | 140 | 163 | 0 | 33.56% |
| 0 | 0 | 207 | 186 | 182 | 231 | 234 | 256 | 0 | 55.63% |
| 1 | 0 | 115 | 99 | 96 | 323 | 321 | 342 | 0 | 76.08% |
| 2 | 0 | 0 | 115 | 99 | 96 | 323 | 321 | 342 | 83.49% |

Even when TD 30 cannot be met numerically, double advantage with no ordinary modifiers yields 33.80% final success through tier shifts. This is intentional under unrestricted tier shifting; it is not permission to attempt an ineligible action.

## 7. Reference implementation and data model

Language-neutral pseudocode (no game-specific attributes):

```text
resolve(G, W, B, R, TD, eligible_modifiers=[], eligible_advantage_sources=[], natural_criticals=true):
    assert each die is an integer in 1..6
    assert each advantage contribution is a signed integer
    raw_total = G + W + B + R
    net_modifier = sum(eligible_modifiers)
    raw_advantage = sum(eligible_advantage_sources)
    net_advantage = clamp(raw_advantage, -2, 2)
    advantage_modifier = 2 × sign(net_advantage)
    advantage_tier_shift = sign(net_advantage) if abs(net_advantage) == 2 else 0
    total_modifier = net_modifier + advantage_modifier
    modified_total = raw_total + total_modifier

    repeated = face occurring at least three times, if any
    if natural_criticals and repeated exists:
        initial_tier = 1 if repeated <= 3 else 8
        natural_critical = true
        orientation = none
    else:
        candidates = roles tied at max(G, W, B)
        priority = [B, W, G] if R <= 3 else [G, W, B]
        orientation = first role in priority belonging to candidates
        orientation_offset = {B: 0, W: 1, G: 2}[orientation]
        initial_tier = (5 if modified_total >= TD else 2) + orientation_offset
        natural_critical = false

    return RollResult(raw_total, net_modifier, raw_advantage, net_advantage,
                      advantage_modifier, advantage_tier_shift, total_modifier,
                      modified_total, initial_tier, orientation, natural_critical,
                      raw_dice=(G,W,B,R), matching_face=repeated, natural_criticals=natural_criticals)

round_effect(amount):
    assert amount >= 0
    if amount == 0:
        return 0
    return max(1, floor(amount + 0.5))

finalize(result, allowed_other_shift=0):
    return clamp(result.initial_tier + result.advantage_tier_shift
                 + allowed_other_shift, 1, 8)

apply(result, ability, context, allowed_other_shift=0):
    roller_tier = finalize(result, allowed_other_shift)
    effect_tier = 9 - roller_tier if harmful_save else roller_tier
    unrounded_amount = ability.base_amount(context) * multiplier[effect_tier]
    # The effect layer performs applicable calculations without intermediate rounding.
    # Use round_effect once where an integer magnitude is required.
    # Respect immunity, absorption, mitigation, caps and valid zero effects.
    execute numerical effect using unrounded_amount and rounding policy
    execute ability.extra_effects[effect_tier]
```

Recommended reusable components: dice resolver; universal multiplier table; ability-specific outcome data; common effect executor. Keep raw dice, raw total, ordinary modifier values and sources, net modifier, advantage sources, raw advantage sum, clamped advantage state, advantage modifier, advantage-tier shift, combined modifier, modified total, TD, initial outcome, natural critical status, independent tier shifts, final roller tier, effect tier, unrounded amounts and resolved amounts distinct for logs, UI, testing and save/reload.

Store multipliers as integer percentages (30, 45, 60, 75, 90, 100, 120, 150) if useful for reproducibility. Use exact decimal or integer/rational arithmetic where practical to avoid floating-point errors at half-integer boundaries. For an integer nonnegative base and an integer percentage with no further calculations, `numerator = base × percentage` and `max(1, floor((numerator + 50) / 100))` implement the rounding policy exactly when the numerator is positive; a zero numerator returns zero.

Probability verification can enumerate all four dice with nested loops from 1 to 6, call `resolve` for each, apply the combined tier shift and clamp, count final roller tiers, and divide counts by 1,296. Calculate expected unrounded effects as the sum of tier probability times its multiplier; for harmful saves use the reversed multiplier array.

## 8. Scope and remaining choices

This specification does not require any particular entity attributes, progression system, creature classifications, named abilities or mandatory default TD. The selection of TDs and modifier sources, modifier limits and stacking policy, advantage-source eligibility and frequency, optional independent tier-shift restrictions, status catalogue, base power curves, caps and mitigation order, effect stacking, target validity and presentation timing remain implementation or future design choices. The multiplier curve is an initial balance choice, not a playtested conclusion.

## 9. Revision history

| Version | Changes |
| --- | --- |
| 0.0.1 | Initial four-dice rules, eight-tier multiplier table, independent attack/save resolution and probability reference. |
| 0.0.2 | Standalone specification; signed additive roll modifiers from eligible sources; modifier limits and stacking choices left open; updated pseudocode and probability guidance. Core dice and multiplier rules unchanged. |
| 0.0.3 | Five-state capped advantage/disadvantage system (±2 roll modifier; double states also shift one tier); cancellation before clamping; universal round-half-up policy with minimum positive integer effect; updated resolution, probability reference and pseudocode. Core dice and multiplier rules unchanged. |
| 4Faam 0.1.0 | Renamed dice foundation 4Faam6; natural critical configuration and skill-check policy; recommended TDs; optional framework modules and toolkit. |
