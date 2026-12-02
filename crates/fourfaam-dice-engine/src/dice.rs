//! Validated universal dice and typed roll traces.

use alloc::vec::Vec;

use crate::budget::Budget;
use crate::error::{Error, InputError};
use crate::limits::Limits;
use crate::rng::RawU64Rng;
use crate::sampling::{sample_below, sample_below_in_draw};

/// The numeric samples and checked exact total from one standard die-pool roll.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct NumericRoll {
    sides: u64,
    #[cfg_attr(
        feature = "serde",
        serde(serialize_with = "crate::serialization::serialize_roll_entries")
    )]
    values: Vec<u64>,
    #[cfg_attr(feature = "serde", serde(skip_serializing))]
    total: u128,
}

impl NumericRoll {
    /// Number of sides on each die.
    #[must_use]
    pub const fn sides(&self) -> u64 {
        self.sides
    }

    /// Individual one-based results in creation/roll order.
    #[must_use]
    pub fn values(&self) -> &[u64] {
        &self.values
    }

    /// Checked exact sum. `u128` covers every `u64` count of `u64`-sided dice.
    #[must_use]
    pub const fn total(&self) -> u128 {
        self.total
    }
}

/// An ordered, equally likely list of signed numeric custom faces.
///
/// Duplicate values are distinct physical faces and are retained in their
/// original positions.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct NumericFaces {
    #[cfg_attr(
        feature = "serde",
        serde(serialize_with = "crate::serialization::serialize_face_entries")
    )]
    values: Vec<i64>,
}

impl NumericFaces {
    /// Validate and retain a nonempty face list under the supplied face limit.
    pub fn new(values: Vec<i64>, limits: Limits) -> Result<Self, Error> {
        limits.validate_face_list_len(values.len())?;
        Ok(Self { values })
    }

    /// Ordered face values, including repeated values.
    #[must_use]
    pub fn values(&self) -> &[i64] {
        &self.values
    }

    /// Return the number of physical faces.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// A validated `NumericFaces` value is never empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }
}

/// A numeric custom-face roll retaining both face positions and signed values.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct NumericFacesRoll {
    #[cfg_attr(feature = "serde", serde(with = "crate::serialization::face_indices"))]
    face_indices: Vec<usize>,
    #[cfg_attr(
        feature = "serde",
        serde(serialize_with = "crate::serialization::serialize_roll_entries")
    )]
    values: Vec<i64>,
    #[cfg_attr(feature = "serde", serde(skip_serializing))]
    total: i128,
}

impl NumericFacesRoll {
    /// Zero-based physical face positions selected in roll order.
    #[must_use]
    pub fn face_indices(&self) -> &[usize] {
        &self.face_indices
    }

    /// Signed numeric samples in roll order.
    #[must_use]
    pub fn values(&self) -> &[i64] {
        &self.values
    }

    /// Checked exact signed sum. `i128` covers every `u64` count of `i64` faces.
    #[must_use]
    pub const fn total(&self) -> i128 {
        self.total
    }
}

/// A programmatically supplied face value and its positive integer weight.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct WeightedFace<T> {
    value: T,
    weight: u64,
}

impl<T> WeightedFace<T> {
    /// Construct a weighted face; zero weight is invalid.
    pub fn new(value: T, weight: u64) -> Result<Self, Error> {
        if weight == 0 {
            return Err(Error::InvalidInput {
                field: "weight",
                reason: InputError::MustBePositive,
            });
        }
        Ok(Self { value, weight })
    }

    /// Borrow the value without requiring it to be numeric or cloneable.
    #[must_use]
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Positive integer weight.
    #[must_use]
    pub const fn weight(&self) -> u64 {
        self.weight
    }
}

/// A validated ordered list of weighted faces with a checked `u64` total.
///
/// Values may be symbolic or otherwise nonnumeric. Roll traces retain stable
/// face positions, and [`WeightedFaces::face`] accesses the corresponding value.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
#[cfg_attr(feature = "serde", serde(bound(serialize = "T: serde::Serialize")))]
pub struct WeightedFaces<T> {
    #[cfg_attr(
        feature = "serde",
        serde(serialize_with = "crate::serialization::serialize_face_entries")
    )]
    faces: Vec<WeightedFace<T>>,
    #[cfg_attr(feature = "serde", serde(skip_serializing))]
    total_weight: u64,
}

impl<T> WeightedFaces<T> {
    /// Validate a nonempty ordered face list and its checked positive total.
    pub fn new(faces: Vec<WeightedFace<T>>, limits: Limits) -> Result<Self, Error> {
        limits.validate_face_list_len(faces.len())?;
        let mut total_weight = 0_u64;
        for face in &faces {
            if face.weight == 0 {
                return Err(Error::InvalidInput {
                    field: "weight",
                    reason: InputError::MustBePositive,
                });
            }
            total_weight = total_weight
                .checked_add(face.weight)
                .ok_or(Error::arithmetic_overflow("summing weighted face weights"))?;
        }
        Ok(Self {
            faces,
            total_weight,
        })
    }

    /// Number of ordered physical face entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// A validated weighted face list is never empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// The checked sum of all face weights.
    #[must_use]
    pub const fn total_weight(&self) -> u64 {
        self.total_weight
    }

    /// Borrow a face payload by its stable zero-based position.
    #[must_use]
    pub fn face(&self, position: usize) -> Option<&T> {
        self.faces.get(position).map(|face| &face.value)
    }

    /// Borrow a weighted entry by its stable zero-based position.
    #[must_use]
    pub fn entry(&self, position: usize) -> Option<&WeightedFace<T>> {
        self.faces.get(position)
    }

    /// Iterate over entries in their deterministic selection order.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &WeightedFace<T>> {
        self.faces.iter()
    }
}

/// A weighted roll trace that retains stable positions into its face list.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct WeightedRoll {
    #[cfg_attr(feature = "serde", serde(with = "crate::serialization::face_indices"))]
    pub(crate) face_indices: Vec<usize>,
}

impl WeightedRoll {
    /// Zero-based physical face positions selected in roll order.
    #[must_use]
    pub fn face_indices(&self) -> &[usize] {
        &self.face_indices
    }

    /// Access the payload for one die through its validated face definition.
    #[must_use]
    pub fn face_at<'a, T>(&self, faces: &'a WeightedFaces<T>, die_index: usize) -> Option<&'a T> {
        self.face_indices
            .get(die_index)
            .and_then(|position| faces.face(*position))
    }

    /// Compute an exact checked total when the referenced payloads are `i64`.
    ///
    /// Symbolic or otherwise nonnumeric payloads need not implement any numeric
    /// conversion; callers use this method only with an explicitly numeric face
    /// list.
    pub fn total_i64(&self, faces: &WeightedFaces<i64>) -> Result<i128, Error> {
        let mut total = 0_i128;
        for &position in &self.face_indices {
            let value = faces.face(position).ok_or(Error::InvalidInput {
                field: "weighted roll face list",
                reason: InputError::FacePositionOutOfBounds,
            })?;
            total = total
                .checked_add(i128::from(*value))
                .ok_or(Error::arithmetic_overflow(
                    "summing weighted i64 face values",
                ))?;
        }
        Ok(total)
    }

    /// Compute an exact checked total when the referenced payloads are `u64`.
    pub fn total_u64(&self, faces: &WeightedFaces<u64>) -> Result<u128, Error> {
        let mut total = 0_u128;
        for &position in &self.face_indices {
            let value = faces.face(position).ok_or(Error::InvalidInput {
                field: "weighted roll face list",
                reason: InputError::FacePositionOutOfBounds,
            })?;
            total = total
                .checked_add(u128::from(*value))
                .ok_or(Error::arithmetic_overflow(
                    "summing weighted u64 face values",
                ))?;
        }
        Ok(total)
    }
}

/// Roll `count` independent standard dice using default policy limits.
pub fn roll_dice<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    sides: u64,
) -> Result<NumericRoll, Error> {
    roll_dice_with_limits(rng, count, sides, Limits::default())
}

/// Roll `count` independent standard dice using explicit policy limits.
pub fn roll_dice_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    sides: u64,
    limits: Limits,
) -> Result<NumericRoll, Error> {
    let mut budget = Budget::new(limits);
    roll_dice_with_budget(rng, count, sides, &mut budget)
}

/// Roll one standard die using default policy limits.
pub fn roll_die<R: RawU64Rng + ?Sized>(rng: &mut R, sides: u64) -> Result<NumericRoll, Error> {
    roll_dice(rng, 1, sides)
}

/// Roll one standard die using explicit policy limits.
pub fn roll_die_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    sides: u64,
    limits: Limits,
) -> Result<NumericRoll, Error> {
    roll_dice_with_limits(rng, 1, sides, limits)
}

/// Roll standard dice while accumulating in a caller-owned per-operation budget.
pub fn roll_dice_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    sides: u64,
    budget: &mut Budget,
) -> Result<NumericRoll, Error> {
    budget.limits().validate_sides(sides)?;
    if count == 0 {
        return Err(Error::InvalidInput {
            field: "count",
            reason: InputError::MustBePositive,
        });
    }

    let count_usize = usize::try_from(count)
        .map_err(|_| Error::arithmetic_overflow("converting dice count to usize"))?;
    budget.preflight_draws(count)?;
    if sides > 1 {
        budget.preflight_raw_calls(count)?;
        budget.preflight_work(count)?;
    }
    let maximum_total = u128::from(count)
        .checked_mul(u128::from(sides))
        .ok_or(Error::arithmetic_overflow("checking maximum dice total"))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count_usize)
        .map_err(|_| Error::AllocationFailed {
            collection: "numeric roll trace",
        })?;

    let mut total = 0_u128;
    for _ in 0..count {
        let offset = sample_below(rng, u128::from(sides), budget)?;
        let offset = u64::try_from(offset)
            .map_err(|_| Error::arithmetic_overflow("converting sampled die index to u64"))?;
        let value = offset.checked_add(1).ok_or(Error::arithmetic_overflow(
            "converting die index to face value",
        ))?;
        total = total
            .checked_add(u128::from(value))
            .ok_or(Error::arithmetic_overflow("summing standard die values"))?;
        values.push(value);
    }
    debug_assert!(total <= maximum_total);
    Ok(NumericRoll {
        sides,
        values,
        total,
    })
}

/// Roll numeric custom faces using default policy limits.
pub fn roll_numeric_faces<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    faces: &NumericFaces,
) -> Result<NumericFacesRoll, Error> {
    roll_numeric_faces_with_limits(rng, count, faces, Limits::default())
}

/// Roll numeric custom faces using explicit policy limits.
pub fn roll_numeric_faces_with_limits<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    faces: &NumericFaces,
    limits: Limits,
) -> Result<NumericFacesRoll, Error> {
    let mut budget = Budget::new(limits);
    roll_numeric_faces_with_budget(rng, count, faces, &mut budget)
}

/// Roll numeric custom faces under a caller-owned budget.
pub fn roll_numeric_faces_with_budget<R: RawU64Rng + ?Sized>(
    rng: &mut R,
    count: u64,
    faces: &NumericFaces,
    budget: &mut Budget,
) -> Result<NumericFacesRoll, Error> {
    budget.limits().validate_face_list_len(faces.len())?;
    let count_usize = validate_count(count, budget)?;
    let face_count = u64::try_from(faces.len())
        .map_err(|_| Error::arithmetic_overflow("converting face-list length to u64"))?;
    let candidate_work = u64::from(face_count > 1);
    let roll_work = count
        .checked_mul(candidate_work)
        .ok_or(Error::arithmetic_overflow("calculating custom-face work"))?;
    let total_work = face_count
        .checked_add(roll_work)
        .ok_or(Error::arithmetic_overflow("calculating custom-face work"))?;
    if face_count > 1 {
        let minimum_raw_calls = count;
        budget.preflight_raw_calls(minimum_raw_calls)?;
    }
    budget.preflight_work(total_work)?;
    budget.charge_work(face_count)?;

    let mut values_iter = faces.values.iter().copied();
    let first = values_iter.next().ok_or(Error::InvalidInput {
        field: "faces",
        reason: InputError::MustNotBeEmpty,
    })?;
    let mut minimum = first;
    let mut maximum = first;
    for value in values_iter {
        minimum = minimum.min(value);
        maximum = maximum.max(value);
    }
    let count_i128 = i128::from(count);
    let _minimum_total =
        i128::from(minimum)
            .checked_mul(count_i128)
            .ok_or(Error::arithmetic_overflow(
                "checking minimum custom-face total",
            ))?;
    let _maximum_total =
        i128::from(maximum)
            .checked_mul(count_i128)
            .ok_or(Error::arithmetic_overflow(
                "checking maximum custom-face total",
            ))?;

    let mut face_indices = Vec::new();
    face_indices
        .try_reserve_exact(count_usize)
        .map_err(|_| Error::AllocationFailed {
            collection: "custom-face roll indices",
        })?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count_usize)
        .map_err(|_| Error::AllocationFailed {
            collection: "custom-face roll trace",
        })?;

    let mut total = 0_i128;
    let face_bound = u128::from(face_count);
    for _ in 0..count {
        budget.begin_draw()?;
        let index = sample_below_in_draw(rng, face_bound, budget)?;
        let index = usize::try_from(index)
            .map_err(|_| Error::arithmetic_overflow("converting sampled face index to usize"))?;
        let value = *faces.values.get(index).ok_or(Error::arithmetic_overflow(
            "mapping sampled custom face index",
        ))?;
        total = total
            .checked_add(i128::from(value))
            .ok_or(Error::arithmetic_overflow(
                "summing custom numeric face values",
            ))?;
        face_indices.push(index);
        values.push(value);
    }
    Ok(NumericFacesRoll {
        face_indices,
        values,
        total,
    })
}

fn validate_count(count: u64, budget: &Budget) -> Result<usize, Error> {
    if count == 0 {
        return Err(Error::InvalidInput {
            field: "count",
            reason: InputError::MustBePositive,
        });
    }
    budget.preflight_draws(count)?;
    usize::try_from(count).map_err(|_| Error::arithmetic_overflow("converting dice count to usize"))
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericRollWire {
    sides: u64,
    #[serde(deserialize_with = "crate::serialization::deserialize_roll_entries")]
    values: Vec<u64>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for NumericRoll {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = NumericRollWire::deserialize(deserializer)?;
        if wire.sides == 0 {
            return Err(serde::de::Error::custom(
                "numeric roll sides must be positive",
            ));
        }
        if wire.values.is_empty() {
            return Err(serde::de::Error::custom(
                "numeric roll values must not be empty",
            ));
        }
        let mut total = 0_u128;
        for &value in &wire.values {
            if value == 0 || value > wire.sides {
                return Err(serde::de::Error::custom(
                    "numeric roll value is outside its one-based side range",
                ));
            }
            total = total
                .checked_add(u128::from(value))
                .ok_or_else(|| serde::de::Error::custom("numeric roll total overflow"))?;
        }
        Ok(Self {
            sides: wire.sides,
            values: wire.values,
            total,
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericFacesWire {
    #[serde(deserialize_with = "crate::serialization::deserialize_face_entries")]
    values: Vec<i64>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for NumericFaces {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = NumericFacesWire::deserialize(deserializer)?;
        Self::new(wire.values, Limits::unlimited()).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericFacesRollWire {
    #[serde(with = "crate::serialization::face_indices")]
    face_indices: Vec<usize>,
    #[serde(deserialize_with = "crate::serialization::deserialize_roll_entries")]
    values: Vec<i64>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for NumericFacesRoll {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = NumericFacesRollWire::deserialize(deserializer)?;
        if wire.values.is_empty() {
            return Err(serde::de::Error::custom(
                "numeric custom-face roll values must not be empty",
            ));
        }
        if wire.face_indices.len() != wire.values.len() {
            return Err(serde::de::Error::custom(
                "numeric custom-face roll indices and values must have equal lengths",
            ));
        }
        let total = wire.values.iter().try_fold(0_i128, |total, &value| {
            total
                .checked_add(i128::from(value))
                .ok_or_else(|| serde::de::Error::custom("numeric custom-face roll total overflow"))
        })?;
        Ok(Self {
            face_indices: wire.face_indices,
            values: wire.values,
            total,
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightedFaceWire<T> {
    value: T,
    weight: u64,
}

#[cfg(feature = "serde")]
impl<'de, T> serde::Deserialize<'de> for WeightedFace<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = WeightedFaceWire::deserialize(deserializer)?;
        Self::new(wire.value, wire.weight).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "T: serde::Deserialize<'de>"))]
struct WeightedFacesWire<T> {
    #[serde(deserialize_with = "crate::serialization::deserialize_face_entries")]
    faces: Vec<WeightedFace<T>>,
}

#[cfg(feature = "serde")]
impl<'de, T> serde::Deserialize<'de> for WeightedFaces<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = WeightedFacesWire::deserialize(deserializer)?;
        Self::new(wire.faces, Limits::unlimited()).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightedRollWire {
    #[serde(with = "crate::serialization::face_indices")]
    face_indices: Vec<usize>,
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for WeightedRoll {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = WeightedRollWire::deserialize(deserializer)?;
        if wire.face_indices.is_empty() {
            return Err(serde::de::Error::custom(
                "weighted roll indices must not be empty",
            ));
        }
        Ok(Self {
            face_indices: wire.face_indices,
        })
    }
}
