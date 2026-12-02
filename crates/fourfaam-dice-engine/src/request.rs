//! Small, statically dispatched requests for the reusable rolling APIs.
//!
//! Requests borrow their dice/profile/expression inputs. They preserve the
//! concrete output and error type and delegate to the existing explicit-RNG
//! implementations; no request is erased behind dynamic dispatch.

use crate::dice::{NumericFaces, NumericFacesRoll, NumericRoll, WeightedFaces, WeightedRoll};
use crate::error::Error;
use crate::limits::Limits;
use crate::random;
use crate::rng::RawU64Rng;

mod sealed {
    pub trait Sealed {}
}

/// A supported, statically dispatched roll operation.
///
/// This trait is sealed: callers select one of the crate's request types rather
/// than implementing a second execution mechanism. Use [`roll`] for explicit
/// RNG state or [`DiceEngine::roll`](crate::DiceEngine::roll) for an owned RNG.
pub trait RollRequest: sealed::Sealed {
    /// Typed value returned by this operation.
    type Output;
    /// Concrete error contract of the delegated implementation.
    type Error;

    /// Execute against the supplied RNG using the caller's global/engine limits.
    #[doc(hidden)]
    fn execute<R: RawU64Rng + ?Sized>(
        &self,
        rng: &mut R,
        global_limits: Limits,
    ) -> Result<Self::Output, Self::Error>;
}

/// Roll a request with the standard global resource policy.
///
/// This is the functional counterpart to [`DiceEngine::roll`](crate::DiceEngine::roll)
/// on a default engine. It consumes only the RNG values required by the
/// canonical operation and preserves the request's concrete result/error type.
pub fn roll<R: RawU64Rng + ?Sized, Q: RollRequest>(
    rng: &mut R,
    request: Q,
) -> Result<Q::Output, Q::Error> {
    roll_with_limits(rng, request, Limits::default())
}

/// Roll a request under explicit global limits intersected with its own policy.
///
/// Each resource cap is the stricter of the two: two `Some` caps use their
/// minimum, one `Some` cap remains active, and only two `None` caps disable the
/// policy. Request-specific FDN evaluation settings are additionally
/// intersected, while their structural limits, trace cap, and rounding policy
/// are retained unchanged. Passing [`Limits::unlimited`] opts out only of the
/// global/engine policy; it cannot relax a request's own limits.
pub fn roll_with_limits<R: RawU64Rng + ?Sized, Q: RollRequest>(
    rng: &mut R,
    request: Q,
    limits: Limits,
) -> Result<Q::Output, Q::Error> {
    request.execute(rng, limits)
}

/// A standard equally probable `count`-by-`sides` roll request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiceRequest {
    count: u64,
    sides: u64,
    limits: Limits,
}

impl DiceRequest {
    /// Request `count` dice, each numbered from one through `sides`.
    #[must_use]
    pub const fn new(count: u64, sides: u64) -> Self {
        Self {
            count,
            sides,
            limits: Limits::unlimited(),
        }
    }

    /// Add request-local policy caps, which can only tighten global limits.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Number of dice requested.
    #[must_use]
    pub const fn count(self) -> u64 {
        self.count
    }

    /// Number of faces per die.
    #[must_use]
    pub const fn sides(self) -> u64 {
        self.sides
    }
}

impl sealed::Sealed for DiceRequest {}

impl RollRequest for DiceRequest {
    type Output = NumericRoll;
    type Error = Error;

    fn execute<R: RawU64Rng + ?Sized>(
        &self,
        rng: &mut R,
        global_limits: Limits,
    ) -> Result<Self::Output, Self::Error> {
        crate::dice::roll_dice_with_limits(
            rng,
            self.count,
            self.sides,
            intersect_limits(global_limits, self.limits),
        )
    }
}

/// A numeric custom-face roll request borrowing its validated face definition.
#[derive(Clone, Copy, Debug)]
pub struct NumericFacesRequest<'a> {
    count: u64,
    faces: &'a NumericFaces,
    limits: Limits,
}

impl<'a> NumericFacesRequest<'a> {
    /// Request `count` rolls from an already-validated ordered face list.
    #[must_use]
    pub const fn new(count: u64, faces: &'a NumericFaces) -> Self {
        Self {
            count,
            faces,
            limits: Limits::unlimited(),
        }
    }

    /// Add request-local policy caps, which can only tighten global limits.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Borrow the reusable custom-face definition.
    #[must_use]
    pub const fn faces(self) -> &'a NumericFaces {
        self.faces
    }
}

impl sealed::Sealed for NumericFacesRequest<'_> {}

impl RollRequest for NumericFacesRequest<'_> {
    type Output = NumericFacesRoll;
    type Error = Error;

    fn execute<R: RawU64Rng + ?Sized>(
        &self,
        rng: &mut R,
        global_limits: Limits,
    ) -> Result<Self::Output, Self::Error> {
        crate::dice::roll_numeric_faces_with_limits(
            rng,
            self.count,
            self.faces,
            intersect_limits(global_limits, self.limits),
        )
    }
}

/// A weighted roll request borrowing its validated ordered definition.
#[derive(Clone, Copy, Debug)]
pub struct WeightedFacesRequest<'a, T> {
    count: u64,
    faces: &'a WeightedFaces<T>,
    limits: Limits,
}

impl<'a, T> WeightedFacesRequest<'a, T> {
    /// Request `count` samples without cloning face payloads.
    #[must_use]
    pub const fn new(count: u64, faces: &'a WeightedFaces<T>) -> Self {
        Self {
            count,
            faces,
            limits: Limits::unlimited(),
        }
    }

    /// Add request-local policy caps, which can only tighten global limits.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Borrow the reusable weighted-face definition.
    #[must_use]
    pub const fn faces(self) -> &'a WeightedFaces<T> {
        self.faces
    }
}

impl<T> sealed::Sealed for WeightedFacesRequest<'_, T> {}

impl<T> RollRequest for WeightedFacesRequest<'_, T> {
    type Output = WeightedRoll;
    type Error = Error;

    fn execute<R: RawU64Rng + ?Sized>(
        &self,
        rng: &mut R,
        global_limits: Limits,
    ) -> Result<Self::Output, Self::Error> {
        random::roll_weighted_with_limits(
            rng,
            self.count,
            self.faces,
            intersect_limits(global_limits, self.limits),
        )
    }
}

#[cfg(feature = "expressions")]
mod expressions {
    use super::{Limits, RawU64Rng, RollRequest, intersect_limits, sealed};
    use crate::fdn::{EvaluationConfig, EvaluationError, EvaluationResult, Expression};

    /// A reusable FDN evaluation request borrowing its immutable expression.
    #[derive(Clone, Copy, Debug)]
    pub struct ExpressionRequest<'a> {
        expression: &'a Expression,
        config: Option<EvaluationConfig>,
        limits: Limits,
    }

    impl<'a> ExpressionRequest<'a> {
        /// Evaluate an existing AST without parsing, cloning, or taking ownership.
        #[must_use]
        pub const fn new(expression: &'a Expression) -> Self {
            Self {
                expression,
                config: None,
                limits: Limits::unlimited(),
            }
        }

        /// Retain explicit FDN structural, dice, rounding, and trace policy.
        #[must_use]
        pub const fn with_config(mut self, config: EvaluationConfig) -> Self {
            self.config = Some(config);
            self
        }

        /// Add request-local Phase 1 caps, which can only tighten global caps.
        #[must_use]
        pub const fn with_limits(mut self, limits: Limits) -> Self {
            self.limits = limits;
            self
        }

        /// Borrow the reusable expression.
        #[must_use]
        pub const fn expression(self) -> &'a Expression {
            self.expression
        }
    }

    impl sealed::Sealed for ExpressionRequest<'_> {}

    impl RollRequest for ExpressionRequest<'_> {
        type Output = EvaluationResult;
        type Error = EvaluationError;

        fn execute<R: RawU64Rng + ?Sized>(
            &self,
            rng: &mut R,
            global_limits: Limits,
        ) -> Result<Self::Output, Self::Error> {
            let mut config = self.config.unwrap_or_default();
            config.expression_limits.dice = intersect_limits(
                intersect_limits(global_limits, self.limits),
                config.expression_limits.dice,
            );
            crate::fdn::evaluate(self.expression, rng, config)
        }
    }

    /// A sampled typed 4Faam6 request using a reusable standard profile.
    #[derive(Clone, Copy, Debug)]
    pub struct StandardProfileRequest<'p, 'a> {
        profile: &'p crate::fourfaam6::standard::StandardProfile,
        options: crate::fourfaam6::FourFaam6Options<'a>,
        config: Option<EvaluationConfig>,
        limits: Limits,
    }

    impl<'p, 'a> StandardProfileRequest<'p, 'a> {
        /// Build a request borrowing the profile and option source lists.
        #[must_use]
        pub const fn new(
            profile: &'p crate::fourfaam6::standard::StandardProfile,
            options: crate::fourfaam6::FourFaam6Options<'a>,
        ) -> Self {
            Self {
                profile,
                options,
                config: None,
                limits: Limits::unlimited(),
            }
        }

        /// Retain explicit FDN structural, dice, rounding, and trace policy.
        #[must_use]
        pub const fn with_config(mut self, config: EvaluationConfig) -> Self {
            self.config = Some(config);
            self
        }

        /// Add request-local Phase 1 caps, which can only tighten global caps.
        #[must_use]
        pub const fn with_limits(mut self, limits: Limits) -> Self {
            self.limits = limits;
            self
        }

        /// Borrow the standard profile definition.
        #[must_use]
        pub const fn profile(self) -> &'p crate::fourfaam6::standard::StandardProfile {
            self.profile
        }
    }

    impl sealed::Sealed for StandardProfileRequest<'_, '_> {}

    impl<'p, 'a> RollRequest for StandardProfileRequest<'p, 'a> {
        type Output = crate::fourfaam6::FourFaam6Result<'a, 'p>;
        type Error = crate::fourfaam6::FourFaam6Error;

        fn execute<R: RawU64Rng + ?Sized>(
            &self,
            rng: &mut R,
            global_limits: Limits,
        ) -> Result<Self::Output, Self::Error> {
            let mut config = self.config.unwrap_or_default();
            config.expression_limits.dice = intersect_limits(
                intersect_limits(global_limits, self.limits),
                config.expression_limits.dice,
            );
            self.profile.roll_with_config(self.options, rng, config)
        }
    }

    /// A sampling-only request for a previously validated generic profile.
    ///
    /// Pure resolution remains an explicit second stage: use the returned
    /// [`ProfileSampled`](crate::fdn::profile::ProfileSampled) raw values and
    /// traces to create borrowed bindings, then call the same preflight's
    /// `reborrow().evaluate(&bindings)` path used for manually supplied facts.
    #[derive(Clone, Copy, Debug)]
    pub struct ProfileSampleRequest<'r, 'p, 'a> {
        preflight: &'r crate::fdn::profile::ProfilePreflight<'p, 'a>,
        config: Option<EvaluationConfig>,
        limits: Limits,
    }

    impl<'r, 'p, 'a> ProfileSampleRequest<'r, 'p, 'a> {
        /// Sample the ordered declarations of an already-preflighted profile.
        #[must_use]
        pub const fn new(preflight: &'r crate::fdn::profile::ProfilePreflight<'p, 'a>) -> Self {
            Self {
                preflight,
                config: None,
                limits: Limits::unlimited(),
            }
        }

        /// Retain explicit FDN structural, dice, rounding, and trace policy.
        #[must_use]
        pub const fn with_config(mut self, config: EvaluationConfig) -> Self {
            self.config = Some(config);
            self
        }

        /// Add request-local Phase 1 caps, which can only tighten global caps.
        #[must_use]
        pub const fn with_limits(mut self, limits: Limits) -> Self {
            self.limits = limits;
            self
        }
    }

    impl sealed::Sealed for ProfileSampleRequest<'_, '_, '_> {}

    impl<'r, 'p, 'a> RollRequest for ProfileSampleRequest<'r, 'p, 'a> {
        type Output = crate::fdn::profile::ProfileSampled<'p>;
        type Error = crate::fdn::profile::ProfileSamplingError;

        fn execute<R: RawU64Rng + ?Sized>(
            &self,
            rng: &mut R,
            global_limits: Limits,
        ) -> Result<Self::Output, Self::Error> {
            let mut config = self.config.unwrap_or_default();
            config.expression_limits.dice = intersect_limits(
                intersect_limits(global_limits, self.limits),
                config.expression_limits.dice,
            );
            crate::fdn::profile::sample(self.preflight, rng, config)
        }
    }
}

#[cfg(feature = "expressions")]
pub use expressions::{ExpressionRequest, ProfileSampleRequest, StandardProfileRequest};

const fn stricter_limit(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(if left < right { left } else { right }),
        (Some(limit), None) | (None, Some(limit)) => Some(limit),
        (None, None) => None,
    }
}

const fn intersect_limits(left: Limits, right: Limits) -> Limits {
    Limits {
        max_work_units: stricter_limit(left.max_work_units, right.max_work_units),
        max_logical_draws: stricter_limit(left.max_logical_draws, right.max_logical_draws),
        max_raw_rng_calls: stricter_limit(left.max_raw_rng_calls, right.max_raw_rng_calls),
        max_die_sides: stricter_limit(left.max_die_sides, right.max_die_sides),
        max_face_list_len: stricter_limit(left.max_face_list_len, right.max_face_list_len),
    }
}
