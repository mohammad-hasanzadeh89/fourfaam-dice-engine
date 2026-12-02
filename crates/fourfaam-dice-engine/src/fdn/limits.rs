//! Configurable expression policy caps layered over Phase 1 limits.

use crate::limits::Limits;

use super::FdnError;

/// An independently configurable FDN structural policy limit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExpressionLimit {
    /// UTF-8 bytes in source text, checked by parser-facing callers before
    /// tokenization. Programmatic expressions have no source byte length.
    SourceBytes,
    /// Total structural nodes: scalar nodes, pool modifiers, and custom faces.
    Nodes,
    /// Longest scalar expression path (a scalar leaf has depth one).
    Depth,
}

/// Policy caps for FDN input and expressions.
///
/// Setting a cap to `None` disables that policy only. The AST remains flat,
/// bounded by `u32` node identities, and is validated/traversed/dropped
/// iteratively. Phase 1's checked [`Limits`] remain in force unless their own
/// eligible policy fields are also disabled; integer representation and
/// arithmetic checks are never disabled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ExpressionLimits {
    /// Maximum UTF-8 source length; parser-facing, not applicable to builders.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_source_bytes: Option<u64>,
    /// Maximum total structural nodes in an expression.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_nodes: Option<u64>,
    /// Maximum scalar expression path depth.
    #[cfg_attr(
        feature = "serde",
        serde(deserialize_with = "crate::serialization::deserialize_required_option")
    )]
    pub max_depth: Option<u64>,
    /// Shared Phase 1 work, draw, raw-call, side, and custom-face limits.
    pub dice: Limits,
}

impl ExpressionLimits {
    /// Safe initial policy defaults from technical spec v3 §7, combined with
    /// the accepted Phase 1 limits.
    #[must_use]
    pub fn defaults() -> Self {
        Self {
            max_source_bytes: Some(4_096),
            max_nodes: Some(1_024),
            max_depth: Some(64),
            dice: Limits::default(),
        }
    }

    /// Disable policy caps for a trusted workload while retaining hard
    /// representation, arithmetic, and iterative-processing guarantees.
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_source_bytes: None,
            max_nodes: None,
            max_depth: None,
            dice: Limits::unlimited(),
        }
    }

    /// Check a source length before tokenization or source-buffer allocation.
    pub fn validate_source_bytes(&self, bytes: usize) -> Result<(), FdnError> {
        let attempted = u64::try_from(bytes).map_err(|_| FdnError::RepresentationLimit {
            resource: "source byte count",
        })?;
        check_expression_limit(
            ExpressionLimit::SourceBytes,
            self.max_source_bytes,
            attempted,
        )
    }

    /// Check a parser's syntactic nesting depth using the shared expression
    /// depth policy. AST builders independently enforce scalar graph depth.
    pub fn validate_nesting_depth(&self, depth: u64) -> Result<(), FdnError> {
        check_expression_limit(ExpressionLimit::Depth, self.max_depth, depth)
    }
}

impl Default for ExpressionLimits {
    fn default() -> Self {
        Self::defaults()
    }
}

pub(crate) fn check_expression_limit(
    resource: ExpressionLimit,
    limit: Option<u64>,
    attempted: u64,
) -> Result<(), FdnError> {
    if let Some(limit) = limit
        && attempted > limit
    {
        return Err(FdnError::ExpressionLimitExceeded {
            resource,
            limit,
            attempted,
        });
    }
    Ok(())
}
