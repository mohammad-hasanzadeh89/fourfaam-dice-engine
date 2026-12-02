//! Raw seeds, canonical seed derivation, and opt-in host entropy.

#[cfg(feature = "entropy")]
use core::fmt;

/// A raw 256-bit seed, represented as its exact 32 bytes.
///
/// Raw seeds are not transformed. Integer and string constructors are separate,
/// optional BLAKE3-based derivation operations (see the `seed-derivation`
/// feature). The byte sequence is suitable for recording and later replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Seed256([u8; 32]);

impl Seed256 {
    /// Construct a raw seed from exactly 32 bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrow the seed's canonical bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Consume the seed and return its exact bytes.
    #[must_use]
    pub const fn into_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Derive a seed from an unsigned 64-bit integer.
    ///
    /// Version 1 hashes the fixed domain `fourfaam-dice-engine/seed\0`, the
    /// little-endian [`crate::version::SEED_DERIVATION_VERSION`], type tag
    /// `0x01`, and the integer's eight little-endian bytes with BLAKE3. This is
    /// distinct from `rand_core::SeedableRng::seed_from_u64`.
    #[cfg(feature = "seed-derivation")]
    #[must_use]
    pub fn from_u64(value: u64) -> Self {
        let mut hasher = derivation_hasher(0x01);
        hasher.update(&value.to_le_bytes());
        Self(*hasher.finalize().as_bytes())
    }

    /// Derive a seed from a UTF-8 string.
    ///
    /// Version 1 hashes the fixed domain `fourfaam-dice-engine/seed\0`, the
    /// little-endian [`crate::version::SEED_DERIVATION_VERSION`], type tag
    /// `0x02`, the UTF-8 byte length as a little-endian `u64`, and then the
    /// exact UTF-8 bytes with BLAKE3. There is no Unicode normalization.
    #[cfg(feature = "seed-derivation")]
    #[must_use]
    pub fn from_utf8(value: &str) -> Self {
        let mut hasher = derivation_hasher(0x02);
        hash_framed_utf8(&mut hasher, value);
        Self(*hasher.finalize().as_bytes())
    }

    /// Derive a named child seed without changing this seed or any RNG state.
    ///
    /// Version 1 hashes the fixed domain `fourfaam-dice-engine/seed\0`, the
    /// little-endian [`crate::version::SEED_DERIVATION_VERSION`], type tag
    /// `0x03`, this seed's 32 raw bytes, the child's UTF-8 byte length as a
    /// little-endian `u64`, and the exact UTF-8 name bytes with BLAKE3. Applying
    /// this operation repeatedly forms a hierarchy. Child results do not
    /// depend on what other children were derived or in which order.
    #[cfg(feature = "seed-derivation")]
    #[must_use]
    pub fn derive_child(&self, name: &str) -> Self {
        let mut hasher = derivation_hasher(0x03);
        hasher.update(&self.0);
        hash_framed_utf8(&mut hasher, name);
        Self(*hasher.finalize().as_bytes())
    }

    /// Obtain a raw seed from the operating system's host entropy source.
    ///
    /// Available only with the opt-in `entropy` feature. The returned bytes are
    /// recordable: once saved, they can be supplied again via [`Self::from_bytes`]
    /// without requiring entropy or the `entropy` feature.
    #[cfg(feature = "entropy")]
    pub fn from_entropy() -> Result<Self, EntropyError> {
        use rand_core::TryRngCore;

        let mut bytes = [0_u8; 32];
        rand_core::OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(EntropyError::OsRandomUnavailable)?;
        Ok(Self(bytes))
    }
}

#[cfg(feature = "seed-derivation")]
fn derivation_hasher(type_tag: u8) -> blake3::Hasher {
    use blake3::Hasher;

    let mut hasher = Hasher::new();
    hasher.update(b"fourfaam-dice-engine/seed\0");
    hasher.update(&crate::version::SEED_DERIVATION_VERSION.to_le_bytes());
    hasher.update(&[type_tag]);
    hasher
}

#[cfg(feature = "seed-derivation")]
fn hash_framed_utf8(hasher: &mut blake3::Hasher, value: &str) {
    // Rust strings are UTF-8 and every supported Rust target has a usize no
    // wider than u64, so this conversion is exact.
    let byte_len = value.len() as u64;
    hasher.update(&byte_len.to_le_bytes());
    hasher.update(value.as_bytes());
}

/// Identifies the kind of failure reported by [`EntropyError`].
#[cfg(feature = "entropy")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropyErrorKind {
    /// The configured operating-system entropy provider returned an error.
    OsRandomUnavailable,
}

/// A structured failure to acquire host entropy.
///
/// This error is returned rather than silently falling back to a deterministic
/// seed. The underlying platform error remains available through [`Self::source`].
#[cfg(feature = "entropy")]
#[derive(Debug)]
pub enum EntropyError {
    /// The operating-system random source failed.
    OsRandomUnavailable(rand_core::OsError),
}

#[cfg(feature = "entropy")]
impl EntropyError {
    /// Return the machine-readable failure kind.
    #[must_use]
    pub const fn kind(&self) -> EntropyErrorKind {
        match self {
            Self::OsRandomUnavailable(_) => EntropyErrorKind::OsRandomUnavailable,
        }
    }

    /// Borrow the underlying operating-system error.
    #[must_use]
    pub const fn source(&self) -> &rand_core::OsError {
        match self {
            Self::OsRandomUnavailable(source) => source,
        }
    }
}

#[cfg(feature = "entropy")]
impl fmt::Display for EntropyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OsRandomUnavailable(source) => {
                write!(f, "operating-system entropy unavailable: {source}")
            }
        }
    }
}

#[cfg(all(feature = "entropy", feature = "std"))]
impl std::error::Error for EntropyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.source())
    }
}
