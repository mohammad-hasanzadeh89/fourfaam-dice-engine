//! Independent version-1 sampling vectors.
//!
//! The oracle below uses exact raw-word intervals for each ticket, rather than
//! reproducing the production multiply-high loop. For word-space size W and
//! bound n, write W = q*n + t. Ticket k accepts exactly
//! [ceil((k*W+t)/n), ceil(((k+1)*W)/n)). Substitution shows both endpoints
//! share ceil((k+1)*t/n), so every ticket interval has length q. Thus all n
//! tickets have exactly q preimages and exactly t raw words are rejected; this
//! is a counting proof, not a statistical test.

use fourfaam_dice_engine::{
    Budget, Limits, RawU64Rng, WeightedFace, WeightedFaces, dice, random, sampling,
};

const WORD_SPACE: u128 = 1_u128 << 64;

#[derive(Debug)]
struct ScriptedProvider {
    words: Vec<u64>,
    observed: Vec<u64>,
}

impl ScriptedProvider {
    fn new(words: &[u64]) -> Self {
        Self {
            words: words.to_vec(),
            observed: Vec::new(),
        }
    }
}

impl RawU64Rng for ScriptedProvider {
    fn next_raw_u64(&mut self) -> u64 {
        let word = self.words[self.observed.len()];
        self.observed.push(word);
        word
    }
}

fn ceil_div(numerator: u128, denominator: u128) -> u128 {
    numerator.div_ceil(denominator)
}

/// The exact accepted raw-word interval for `ticket` at a given word width.
/// Callers use widths/bounds for which the displayed products fit in `u128`.
fn accepted_interval(word_space: u128, bound: u128, ticket: u128) -> (u128, u128) {
    assert!(bound > 0 && bound <= word_space);
    assert!(ticket < bound);
    let rejected_prefix = word_space % bound;
    let first = ceil_div(ticket * word_space + rejected_prefix, bound);
    let past_last = ceil_div((ticket + 1) * word_space, bound);
    (first, past_last)
}

/// Map a raw word using interval membership, not multiply-high arithmetic.
fn interval_oracle(raw: u64, bound: u128) -> Option<u128> {
    assert!(bound > 0 && bound <= WORD_SPACE);
    if bound == WORD_SPACE {
        return Some(u128::from(raw));
    }

    // Find the last ticket whose accepted interval starts no later than raw.
    let raw = u128::from(raw);
    let mut low = 0_u128;
    let mut high = bound;
    while low < high {
        let middle = low + (high - low) / 2;
        let (first, _) = accepted_interval(WORD_SPACE, bound, middle);
        if first <= raw {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low == 0 {
        return None;
    }
    let ticket = low - 1;
    let (first, past_last) = accepted_interval(WORD_SPACE, bound, ticket);
    (raw >= first && raw < past_last).then_some(ticket)
}

#[test]
fn exact_interval_count_gives_equal_preimages_without_sampling() {
    // Exhaustively account for a reduced 8-bit word space. This checks the
    // interval construction over every bound while the algebra above extends
    // the same count to W=2^64 without enumerating its raw words.
    const REDUCED_SPACE: u128 = 256;
    for bound in 1..=REDUCED_SPACE {
        let per_ticket = REDUCED_SPACE / bound;
        let mut counts = vec![0_u128; usize::try_from(bound).unwrap()];
        let mut rejected = 0_u128;

        for raw in 0..REDUCED_SPACE {
            let ticket = (0..bound).find(|&candidate| {
                let (first, past_last) = accepted_interval(REDUCED_SPACE, bound, candidate);
                first <= raw && raw < past_last
            });
            if let Some(ticket) = ticket {
                counts[usize::try_from(ticket).unwrap()] += 1;
            } else {
                rejected += 1;
            }
        }

        assert!(counts.iter().all(|&count| count == per_ticket));
        assert_eq!(rejected, REDUCED_SPACE % bound);
    }
}

#[test]
fn small_bound_rejection_and_adjacent_ticket_interval_edges_match_oracle() {
    // For bound 5, zero has low residue 0 < W mod 5 (=1) and is rejected;
    // raw word 1 is accepted as ticket 0.
    let mut provider = ScriptedProvider::new(&[0, 1]);
    let mut budget = Budget::default();
    assert_eq!(interval_oracle(0, 5), None);
    assert_eq!(interval_oracle(1, 5), Some(0));
    assert_eq!(
        sampling::sample_below(&mut provider, 5, &mut budget).unwrap(),
        0
    );
    assert_eq!(provider.observed, [0, 1]);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);

    // Bound 3 has W=3q+1. The interval boundary ceil(W/3)=q+1 is
    // ticket 1's first preimage: q is ticket 0 and q+1 is ticket 1.
    let boundary = WORD_SPACE / 3 + 1;
    let words = [
        u64::try_from(boundary - 1).unwrap(),
        u64::try_from(boundary).unwrap(),
    ];
    let mut provider = ScriptedProvider::new(&words);
    let mut budget = Budget::default();
    assert_eq!(interval_oracle(words[0], 3), Some(0));
    assert_eq!(interval_oracle(words[1], 3), Some(1));
    assert_eq!(
        sampling::sample_below(&mut provider, 3, &mut budget).unwrap(),
        0
    );
    assert_eq!(
        sampling::sample_below(&mut provider, 3, &mut budget).unwrap(),
        1
    );
    assert_eq!(provider.observed, words);
    assert_eq!(budget.usage().logical_draws, 2);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);
}

#[test]
fn power_of_two_boundary_near_max_reject_threshold_and_full_width_identity() {
    // A power-of-two bound partitions the full raw domain into equal adjacent
    // intervals. Check the word immediately before and at ticket 7's boundary.
    let bound = 16;
    let boundary = 7 * (WORD_SPACE / bound);
    let words = [
        u64::try_from(boundary - 1).unwrap(),
        u64::try_from(boundary).unwrap(),
    ];
    assert_eq!(interval_oracle(words[0], bound), Some(6));
    assert_eq!(interval_oracle(words[1], bound), Some(7));
    let mut provider = ScriptedProvider::new(&words);
    let mut budget = Budget::default();
    assert_eq!(
        sampling::sample_below(&mut provider, bound, &mut budget).unwrap(),
        6
    );
    assert_eq!(
        sampling::sample_below(&mut provider, bound, &mut budget).unwrap(),
        7
    );
    assert_eq!(provider.observed, words);
    assert_eq!(budget.usage().logical_draws, 2);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);

    // For n=W-1, t=W mod n=1. Raw 0 has low residue t-1=0 and must
    // reject; raw W-1 has low residue exactly t=1 and maps to n-1.
    let near_max_bound = u128::from(u64::MAX);
    let near_max_words = [0, u64::MAX];
    assert_eq!(interval_oracle(near_max_words[0], near_max_bound), None);
    assert_eq!(
        interval_oracle(near_max_words[1], near_max_bound),
        Some(near_max_bound - 1)
    );
    let mut provider = ScriptedProvider::new(&near_max_words);
    let mut budget = Budget::default();
    assert_eq!(
        sampling::sample_below(&mut provider, near_max_bound, &mut budget).unwrap(),
        near_max_bound - 1
    );
    assert_eq!(provider.observed, near_max_words);
    assert_eq!(budget.usage().logical_draws, 1);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);

    // The full 2^64 domain is identity, including both endpoint raw words.
    let full_width_words = [0, u64::MAX];
    let mut provider = ScriptedProvider::new(&full_width_words);
    let mut budget = Budget::default();
    for word in full_width_words {
        assert_eq!(
            sampling::sample_below(&mut provider, WORD_SPACE, &mut budget).unwrap(),
            u128::from(word)
        );
    }
    assert_eq!(provider.observed, full_width_words);
    assert_eq!(budget.usage().logical_draws, 2);
    assert_eq!(budget.usage().raw_rng_calls, 2);
    assert_eq!(budget.usage().work_units, 2);
}

#[test]
fn composed_dice_chance_weighted_ticket_and_shuffle_preserve_raw_order() {
    let weight_ticket = ceil_div(2 * WORD_SPACE, 5);
    let third_ticket_one = ceil_div(WORD_SPACE, 3);
    let half_domain = WORD_SPACE / 2;
    let script = [
        u64::MAX,                                 // d32 -> ticket 31, face 32
        u64::MAX,                                 // 2/5 chance -> ticket 4, failure
        u64::try_from(weight_ticket).unwrap(),    // total weight 5 -> ticket 2
        0,                                        // shuffle bound 4 -> index 0
        0,                                        // shuffle bound 3 -> rejected
        u64::try_from(third_ticket_one).unwrap(), // then ticket 1
        u64::try_from(half_domain).unwrap(),      // shuffle bound 2 -> index 1
    ];
    let mut provider = ScriptedProvider::new(&script);
    let mut budget = Budget::default();

    // d1 is one logical draw but consumes no raw word.
    let d1 = dice::roll_dice_with_budget(&mut provider, 1, 1, &mut budget).unwrap();
    assert_eq!(d1.values(), [1]);
    assert!(provider.observed.is_empty());
    assert_eq!(interval_oracle(script[0], 32), Some(31));
    let d32 = dice::roll_dice_with_budget(&mut provider, 1, 32, &mut budget).unwrap();
    assert_eq!(d32.values(), [32]);
    assert_eq!(d32.total(), 32);

    assert_eq!(interval_oracle(script[1], 5), Some(4));
    assert!(!random::chance_with_budget(&mut provider, 2, 5, &mut budget).unwrap());

    let faces = WeightedFaces::new(
        vec![
            WeightedFace::new("first", 2).unwrap(),
            WeightedFace::new("second", 3).unwrap(),
        ],
        Limits::default(),
    )
    .unwrap();
    assert_eq!(
        interval_oracle(u64::try_from(weight_ticket).unwrap(), 5),
        Some(2)
    );
    assert_eq!(
        random::weighted_choose_with_budget(&mut provider, &faces, &mut budget).unwrap(),
        &"second"
    );

    assert_eq!(interval_oracle(script[3], 4), Some(0));
    assert_eq!(interval_oracle(script[4], 3), None);
    assert_eq!(interval_oracle(script[5], 3), Some(1));
    assert_eq!(interval_oracle(script[6], 2), Some(1));
    let mut cards = [1, 2, 3, 4];
    random::shuffle_with_budget(&mut provider, &mut cards, &mut budget).unwrap();
    assert_eq!(cards, [4, 3, 2, 1]);
    assert_eq!(provider.observed, script);
    assert_eq!(budget.usage().logical_draws, 7);
    assert_eq!(budget.usage().raw_rng_calls, 7);
    // Seven raw candidates plus two ordered weighted-face scan entries.
    assert_eq!(budget.usage().work_units, 9);
}
