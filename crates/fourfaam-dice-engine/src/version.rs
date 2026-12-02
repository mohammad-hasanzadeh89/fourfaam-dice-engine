//! Named deterministic-contract versions.
//!
//! These constants reserve the initial version number for the corresponding
//! contract. A contract is not implemented merely because its constant is
//! present; each implemented contract must document and test its behavior.

/// Version of the raw RNG and generator output contract.
pub const RNG_CONTRACT_VERSION: u16 = 1;
/// Version of the canonical seed-derivation contract.
pub const SEED_DERIVATION_VERSION: u16 = 1;
/// Version of integer-to-die sampling and its raw-word consumption order.
pub const DICE_SAMPLING_VERSION: u16 = 1;
/// Version of the engine's mathematical evaluation rules.
pub const MATHEMATICAL_RULES_VERSION: u16 = 1;
/// Version of FDN notation semantics.
pub const FDN_NOTATION_VERSION: u16 = 1;
/// Version of the FDN rule-profile schema.
pub const FDN_RULE_PROFILE_SCHEMA_VERSION: u16 = 1;
/// Version of portable RNG snapshot data.
pub const SNAPSHOT_SCHEMA_VERSION: u16 = 1;
