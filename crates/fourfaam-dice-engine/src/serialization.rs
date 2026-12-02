//! Optional, format-independent Serde support shared by portable public data.
//!
//! This module does not select or prescribe a codec. Collection limits are
//! part of this crate's Serde schema policy, independent of operation-time
//! [`crate::limits::Limits`].

use alloc::vec::Vec;
use core::fmt;
use serde::Serializer;
use serde::de::{Deserialize, Deserializer, SeqAccess, Visitor};
use serde::ser::SerializeSeq;

/// Deserialize an optional value while requiring the containing field to be
/// present. Explicit `null` remains `None`; an omitted field is an error.
pub(crate) fn deserialize_required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Maximum number of entries accepted when decoding a face definition.
///
/// This matches the default [`crate::limits::Limits::max_face_list_len`], but
/// is also enforced for definitions created under custom or unlimited runtime
/// limits. It bounds the outer collection only; generic face payloads remain
/// subject to their own deserializer's limits.
pub const MAX_SERDE_FACE_ENTRIES: usize = 100_000;

/// Maximum number of entries accepted when decoding a roll trace.
///
/// This is a wire/schema safety bound, not a change to runtime draw limits.
pub const MAX_SERDE_ROLL_ENTRIES: usize = 1_000_000;

/// Decode a collection without using the deserializer's possibly untrusted
/// size hint to reserve memory.
///
/// At most `maximum` values are retained. The next value, if present, is
/// deserialized only to determine that the sequence exceeds its cap, then
/// rejected. Calls reserve fallibly one element at a time before retaining it.
pub(crate) fn deserialize_bounded_vec<'de, D, T>(
    deserializer: D,
    maximum: usize,
) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct BoundedVecVisitor<T> {
        maximum: usize,
        marker: core::marker::PhantomData<T>,
    }

    impl<'de, T> Visitor<'de> for BoundedVecVisitor<T>
    where
        T: Deserialize<'de>,
    {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                formatter,
                "a sequence with at most {} entries",
                self.maximum
            )
        }

        fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let mut values = Vec::new();
            loop {
                if values.len() == self.maximum {
                    if sequence.next_element::<T>()?.is_some() {
                        return Err(serde::de::Error::custom(
                            "sequence exceeds the configured Serde collection limit",
                        ));
                    }
                    return Ok(values);
                }

                values.try_reserve(1).map_err(|_| {
                    serde::de::Error::custom("unable to reserve bounded Serde collection")
                })?;
                match sequence.next_element()? {
                    Some(value) => values.push(value),
                    None => return Ok(values),
                }
            }
        }
    }

    deserializer.deserialize_seq(BoundedVecVisitor {
        maximum,
        marker: core::marker::PhantomData,
    })
}

/// Serialize a face-definition entry list under the public wire cap.
pub(crate) fn serialize_face_entries<T, S>(values: &[T], serializer: S) -> Result<S::Ok, S::Error>
where
    T: serde::Serialize,
    S: Serializer,
{
    serialize_bounded_slice(values, MAX_SERDE_FACE_ENTRIES, serializer)
}

/// Serialize a roll-trace entry list under the public wire cap.
pub(crate) fn serialize_roll_entries<T, S>(values: &[T], serializer: S) -> Result<S::Ok, S::Error>
where
    T: serde::Serialize,
    S: Serializer,
{
    serialize_bounded_slice(values, MAX_SERDE_ROLL_ENTRIES, serializer)
}

fn serialize_bounded_slice<T, S>(
    values: &[T],
    maximum: usize,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    T: serde::Serialize,
    S: Serializer,
{
    if values.len() > maximum {
        return Err(serde::ser::Error::custom(
            "sequence exceeds the configured Serde collection limit",
        ));
    }
    let mut sequence = serializer.serialize_seq(Some(values.len()))?;
    for value in values {
        sequence.serialize_element(value)?;
    }
    sequence.end()
}

/// Deserialize a face-definition entry list under the public wire cap.
pub(crate) fn deserialize_face_entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    deserialize_bounded_vec(deserializer, MAX_SERDE_FACE_ENTRIES)
}

/// Deserialize a roll-trace entry list under the public wire cap.
pub(crate) fn deserialize_roll_entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    deserialize_bounded_vec(deserializer, MAX_SERDE_ROLL_ENTRIES)
}

macro_rules! decimal_string_module {
    ($module:ident, $ty:ty, $maximum_digits:expr) => {
        pub(crate) mod $module {
            use core::fmt;
            use serde::Serializer;
            use serde::de::{self, Deserializer, Visitor};

            pub fn serialize<S>(value: &$ty, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.collect_str(value)
            }

            pub(crate) fn parse(value: &str) -> Result<$ty, &'static str> {
                let bytes = value.as_bytes();
                if bytes.is_empty()
                    || bytes.len() > $maximum_digits
                    || (bytes.len() > 1 && bytes[0] == b'0')
                    || !bytes.iter().all(u8::is_ascii_digit)
                {
                    return Err("invalid canonical unsigned decimal string");
                }
                value
                    .parse::<$ty>()
                    .map_err(|_| "unsigned decimal value is out of range")
            }

            pub fn deserialize<'de, D>(deserializer: D) -> Result<$ty, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct DecimalVisitor;

                impl<'de> Visitor<'de> for DecimalVisitor {
                    type Value = $ty;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a canonical unsigned decimal string")
                    }

                    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        super::$module::parse(value).map_err(E::custom)
                    }
                }

                deserializer.deserialize_str(DecimalVisitor)
            }
        }
    };
}

macro_rules! decimal_signed_string_module {
    ($module:ident, $ty:ty, $maximum_digits:expr) => {
        pub(crate) mod $module {
            use core::fmt;
            use serde::Serializer;
            use serde::de::{self, Deserializer, Visitor};

            pub fn serialize<S>(value: &$ty, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.collect_str(value)
            }

            pub(crate) fn parse(value: &str) -> Result<$ty, &'static str> {
                let bytes = value.as_bytes();
                let (negative, digits) = match bytes.first() {
                    Some(b'-') => (true, &bytes[1..]),
                    _ => (false, bytes),
                };
                if digits.is_empty()
                    || bytes.len() > $maximum_digits
                    || !digits.iter().all(u8::is_ascii_digit)
                    || (digits.len() > 1 && digits[0] == b'0')
                    || (negative && digits == b"0")
                {
                    return Err("invalid canonical signed decimal string");
                }
                value
                    .parse::<$ty>()
                    .map_err(|_| "signed decimal value is out of range")
            }

            pub fn deserialize<'de, D>(deserializer: D) -> Result<$ty, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct DecimalVisitor;

                impl<'de> Visitor<'de> for DecimalVisitor {
                    type Value = $ty;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a canonical signed decimal string")
                    }

                    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        super::$module::parse(value).map_err(E::custom)
                    }
                }

                deserializer.deserialize_str(DecimalVisitor)
            }
        }
    };
}

#[cfg(feature = "chacha8")]
decimal_string_module!(decimal_u64, u64, 20);
decimal_string_module!(decimal_u128, u128, 39);
decimal_signed_string_module!(decimal_i128, i128, 40);

/// Canonical optional unsigned decimal encoding for wide JSON integers.
pub(crate) mod option_decimal_u128 {
    use alloc::string::{String, ToString};
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &Option<u128>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            Some(number) => serializer.serialize_some(&number.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<u128>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::<String>::deserialize(deserializer)?
            .as_deref()
            .map(super::decimal_u128::parse)
            .transpose()
            .map_err(D::Error::custom)
    }
}

/// Serialize `usize` face indices as portable `u64` sequence elements.
pub(crate) mod face_indices {
    use super::{MAX_SERDE_FACE_ENTRIES, MAX_SERDE_ROLL_ENTRIES, deserialize_bounded_vec};
    use alloc::vec::Vec;
    use serde::Serializer;
    use serde::de::{self, Deserializer};
    use serde::ser::SerializeSeq;

    pub fn serialize<S>(indices: &[usize], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if indices.len() > MAX_SERDE_ROLL_ENTRIES {
            return Err(serde::ser::Error::custom(
                "sequence exceeds the configured Serde collection limit",
            ));
        }
        let mut sequence = serializer.serialize_seq(Some(indices.len()))?;
        for &index in indices {
            let index = u64::try_from(index)
                .map_err(|_| serde::ser::Error::custom("face index exceeds portable u64"))?;
            if index >= MAX_SERDE_FACE_ENTRIES as u64 {
                return Err(serde::ser::Error::custom(
                    "face index is outside the maximum portable face-definition range",
                ));
            }
            sequence.serialize_element(&index)?;
        }
        sequence.end()
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<usize>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire_indices: Vec<u64> = deserialize_bounded_vec(deserializer, MAX_SERDE_ROLL_ENTRIES)?;
        let mut indices = Vec::new();
        indices.try_reserve_exact(wire_indices.len()).map_err(|_| {
            de::Error::custom("unable to reserve bounded Serde face-index collection")
        })?;
        for index in wire_indices {
            if index >= MAX_SERDE_FACE_ENTRIES as u64 {
                return Err(de::Error::custom(
                    "face index is outside the maximum portable face-definition range",
                ));
            }
            indices.push(usize::try_from(index).map_err(|_| {
                de::Error::custom("face index is not representable on this target")
            })?);
        }
        Ok(indices)
    }
}

#[cfg(test)]
mod tests {
    use super::deserialize_bounded_vec;
    use alloc::string::ToString;
    use serde::Deserializer;
    use serde::de::{self, DeserializeSeed, SeqAccess, Visitor};

    struct LyingDeserializer;

    impl<'de> Deserializer<'de> for LyingDeserializer {
        type Error = serde::de::value::Error;

        fn deserialize_any<V>(self, _visitor: V) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>,
        {
            Err(de::Error::custom("unexpected deserialize_any"))
        }

        fn deserialize_seq<V>(self, visitor: V) -> Result<V::Value, Self::Error>
        where
            V: Visitor<'de>,
        {
            visitor.visit_seq(LyingSeq { yielded: false })
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option
            unit unit_struct newtype_struct tuple tuple_struct map struct enum identifier ignored_any
        }
    }

    struct LyingSeq {
        yielded: bool,
    }

    impl<'de> SeqAccess<'de> for LyingSeq {
        type Error = serde::de::value::Error;

        fn next_element_seed<T>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>
        where
            T: DeserializeSeed<'de>,
        {
            if self.yielded {
                return Ok(None);
            }
            self.yielded = true;
            seed.deserialize(serde::de::value::U8Deserializer::new(7))
                .map(Some)
        }

        fn size_hint(&self) -> Option<usize> {
            Some(usize::MAX)
        }
    }

    #[test]
    fn ignores_untrusted_size_hint_and_accepts_actual_sequence() {
        let values = deserialize_bounded_vec::<_, u8>(LyingDeserializer, 1).unwrap();
        assert_eq!(values, [7]);
    }

    #[test]
    fn bounded_vec_rejects_an_extra_value_without_retaining_it() {
        let error: serde::de::value::Error = deserialize_bounded_vec::<_, u8>(
            serde::de::value::SeqDeserializer::new([1_u8, 2].into_iter()),
            1,
        )
        .unwrap_err();
        assert!(error.to_string().contains("collection limit"));
    }
}
