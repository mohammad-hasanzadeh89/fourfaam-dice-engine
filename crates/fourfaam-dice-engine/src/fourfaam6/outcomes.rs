//! Generic eight-row 4Faam6 outcome tables and independent percentage defaults.
//!
//! Tables are indexed either by the final roller tier or, when explicitly
//! requested for effect-perspective consequence data, the compatibility effect
//! tier. Saving-throw percentages use final roller-tier indexes just like
//! direct percentages; they are stored independently rather than calculated by
//! inverting a tier at lookup time.

use crate::exact::{ExactError, ExactRational};

use super::{Outcome, RollerTier, TierIndex};

#[cfg(feature = "serde")]
impl<T> serde::Serialize for OutcomeTable<T>
where
    T: serde::Serialize,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeSeq;

        let mut sequence = serializer.serialize_seq(Some(8))?;
        for entry in &self.entries {
            sequence.serialize_element(entry)?;
        }
        sequence.end()
    }
}

#[cfg(feature = "serde")]
impl<'de, T> serde::Deserialize<'de> for OutcomeTable<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use alloc::vec::Vec;
        use core::fmt;
        use core::marker::PhantomData;
        use serde::de::{IgnoredAny, SeqAccess, Visitor};

        struct TableVisitor<T>(PhantomData<T>);

        impl<'de, T> Visitor<'de> for TableVisitor<T>
        where
            T: serde::Deserialize<'de>,
        {
            type Value = OutcomeTable<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence containing exactly eight outcome entries")
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut entries = Vec::new();
                entries
                    .try_reserve_exact(8)
                    .map_err(serde::de::Error::custom)?;
                for index in 0..8 {
                    match sequence.next_element()? {
                        Some(entry) => entries.push(entry),
                        None => return Err(serde::de::Error::invalid_length(index, &self)),
                    }
                }
                if sequence.next_element::<IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::invalid_length(9, &self));
                }
                let entries: [T; 8] = entries.try_into().map_err(|values: Vec<T>| {
                    serde::de::Error::invalid_length(values.len(), &self)
                })?;
                Ok(OutcomeTable::new(entries))
            }
        }

        deserializer.deserialize_seq(TableVisitor(PhantomData))
    }
}

/// The default direct-effect percentages, indexed by final roller tier.
pub const DEFAULT_DIRECT_PERCENTAGES: [i128; 8] = [30, 45, 60, 75, 90, 100, 120, 150];

/// The default harmful-saving-throw percentages, indexed by final roller tier.
///
/// This is independently stored and is not derived by inverting the direct
/// table. Its values happen to reproduce the standard harmful-save behavior.
pub const DEFAULT_SAVING_THROW_PERCENTAGES: [i128; 8] = [150, 120, 100, 90, 75, 60, 45, 30];

/// A fixed eight-entry table for 4Faam6 outcome data.
///
/// Values may be arbitrary caller-owned data and need not implement [`Copy`].
/// Construction takes an array, so the table always has exactly eight entries;
/// no dynamic cardinality validation or runtime bounds handling is needed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutcomeTable<T> {
    entries: [T; 8],
}

impl<T> OutcomeTable<T> {
    /// Construct a table from exactly eight entries, in tier order (1 through
    /// 8).
    #[must_use]
    pub const fn new(entries: [T; 8]) -> Self {
        Self { entries }
    }

    /// Borrow an entry using its one-based typed roller/effect tier.
    #[must_use]
    pub fn get_tier(&self, tier: RollerTier) -> &T {
        self.get_index(tier.index())
    }

    /// Borrow an entry using its zero-based typed tier index.
    #[must_use]
    pub fn get_index(&self, index: TierIndex) -> &T {
        &self.entries[index.as_usize()]
    }

    /// Borrow an entry using its typed outcome label.
    #[must_use]
    pub fn get_outcome(&self, outcome: Outcome) -> &T {
        self.get_tier(outcome_tier(outcome))
    }

    /// Borrow all eight entries in tier order.
    #[must_use]
    pub const fn as_array(&self) -> &[T; 8] {
        &self.entries
    }

    /// Consume the table and return its eight entries in tier order.
    #[must_use]
    pub fn into_array(self) -> [T; 8] {
        self.entries
    }
}

impl OutcomeTable<i128> {
    /// Exactly scale `amount` by the percentage at a one-based typed tier.
    ///
    /// This delegates to [`ExactRational::checked_scale_percent`]. It never
    /// rounds, applies a minimum, or performs mitigation.
    pub fn checked_scale_tier(
        &self,
        amount: ExactRational,
        tier: RollerTier,
    ) -> Result<ExactRational, ExactError> {
        amount.checked_scale_percent(*self.get_tier(tier))
    }

    /// Exactly scale `amount` by the percentage at a zero-based typed index.
    ///
    /// This delegates to [`ExactRational::checked_scale_percent`]. It never
    /// rounds, applies a minimum, or performs mitigation.
    pub fn checked_scale_index(
        &self,
        amount: ExactRational,
        index: TierIndex,
    ) -> Result<ExactRational, ExactError> {
        amount.checked_scale_percent(*self.get_index(index))
    }
}

/// Independently configurable direct and harmful-saving-throw percentages.
///
/// Both tables are indexed by the final roller tier. Replacing one table does
/// not alter the other. The compatibility effect-tier inversion is available
/// separately from [`crate::fourfaam6::FourFaam6Result`] for consequence tables
/// intentionally authored from the effect perspective.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutcomePercentages {
    direct: OutcomeTable<i128>,
    saving_throw: OutcomeTable<i128>,
}

impl OutcomePercentages {
    /// Construct independent direct and saving-throw tables.
    #[must_use]
    pub const fn new(direct: OutcomeTable<i128>, saving_throw: OutcomeTable<i128>) -> Self {
        Self {
            direct,
            saving_throw,
        }
    }

    /// Borrow the direct-effect table, indexed by final roller tier.
    #[must_use]
    pub const fn direct(&self) -> &OutcomeTable<i128> {
        &self.direct
    }

    /// Borrow the saving-throw table, indexed by final roller tier.
    #[must_use]
    pub const fn saving_throw(&self) -> &OutcomeTable<i128> {
        &self.saving_throw
    }

    /// Replace only the direct-effect table.
    pub fn set_direct(&mut self, table: OutcomeTable<i128>) {
        self.direct = table;
    }

    /// Replace only the harmful-saving-throw table.
    pub fn set_saving_throw(&mut self, table: OutcomeTable<i128>) {
        self.saving_throw = table;
    }

    /// Return a copy with only its direct-effect table replaced.
    #[must_use]
    pub fn with_direct(mut self, table: OutcomeTable<i128>) -> Self {
        self.set_direct(table);
        self
    }

    /// Return a copy with only its harmful-saving-throw table replaced.
    #[must_use]
    pub fn with_saving_throw(mut self, table: OutcomeTable<i128>) -> Self {
        self.set_saving_throw(table);
        self
    }
}

impl Default for OutcomePercentages {
    fn default() -> Self {
        Self::new(
            OutcomeTable::new(DEFAULT_DIRECT_PERCENTAGES),
            OutcomeTable::new(DEFAULT_SAVING_THROW_PERCENTAGES),
        )
    }
}

const fn outcome_tier(outcome: Outcome) -> RollerTier {
    match outcome {
        Outcome::CriticalFailure => RollerTier::CriticalFailure,
        Outcome::NegativeFailure => RollerTier::NegativeFailure,
        Outcome::NeutralFailure => RollerTier::NeutralFailure,
        Outcome::PositiveFailure => RollerTier::PositiveFailure,
        Outcome::NegativeSuccess => RollerTier::NegativeSuccess,
        Outcome::NeutralSuccess => RollerTier::NeutralSuccess,
        Outcome::PositiveSuccess => RollerTier::PositiveSuccess,
        Outcome::CriticalSuccess => RollerTier::CriticalSuccess,
    }
}
