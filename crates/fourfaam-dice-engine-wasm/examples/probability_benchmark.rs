//! Direct native probability-solver timing example for reproducible local
//! measurements. Setup, validation, and JSON reporting are outside each solve
//! interval; these timings are not cross-machine performance guarantees.

use std::error::Error;
use std::hint::black_box;
use std::time::Instant;

use fourfaam_dice_engine::exact::RoundingConfig;
use fourfaam_dice_engine::fdn::profile::{ProfileBuilder, ValueRef};
use fourfaam_dice_engine::fdn::{self, ExpressionLimits};
use fourfaam_dice_engine::fourfaam6::{FourFaam6Options, OutcomePercentages, standard_profile};
use fourfaam_dice_engine::probability::{
    ExplodingStandardDie, ProbabilityControl, ProbabilityError, ProbabilityLimits,
    ProbabilityResource, finite_expression, finite_profile, fourfaam6_statistics, standard_dice,
};
use serde_json::{Value, json};

const WARMUP_RUNS: usize = 3;
const MEASURED_RUNS: usize = 15;

fn main() -> Result<(), Box<dyn Error>> {
    let default_limits = ProbabilityLimits::default();
    let mut cases = Vec::new();

    // Construct all fixed input data before timing.
    let standard_limits = default_limits;
    let (standard_times, standard_result) = sample(
        || standard_dice(2, 6, standard_limits, ProbabilityControl::default()),
        require_success,
    )?;
    let standard_pmf = standard_result?;
    let standard_rows = standard_pmf.rows().len();
    assert_eq!(standard_rows, 11, "standard 2d6 row count");
    cases.push(case_record(
        "standard-2d6",
        "standard_dice",
        json!({"count":2,"sides":6}),
        standard_limits,
        Some(standard_pmf.usage()),
        json!({
            "kind":"finite_pmf",
            "row_count":standard_rows,
            "failure_mass":fraction(standard_pmf.failure_mass())
        }),
        &standard_times,
    ));

    let scalar_source = "2d[0,1]!1kh1";
    let scalar_expression = fdn::parse(scalar_source)?;
    let scalar_expression_limits = ExpressionLimits::default();
    let scalar_rounding = RoundingConfig::default();
    let scalar_limits = default_limits;
    let (scalar_times, scalar_result) = sample(
        || {
            finite_expression(
                &scalar_expression,
                scalar_expression_limits,
                scalar_rounding,
                scalar_limits,
                ProbabilityControl::default(),
            )
        },
        require_composed_scalar_rejection,
    )?;
    let scalar_outcome = match scalar_result {
        Err(ProbabilityError::Unsupported {
            capability: "finite FDN pool modifiers",
            reason: "unbounded explosions do not compose with finite pool modifiers",
        }) => json!({
            "kind":"solver_failure",
            "error":{
                "kind":"unsupported",
                "capability":"finite FDN pool modifiers",
                "reason":"unbounded explosions do not compose with finite pool modifiers"
            }
        }),
        Err(error) => return Err(Box::new(error)),
        Ok(_) => return Err(
            "composed scalar unexpectedly succeeded; expected the documented unsupported result"
                .into(),
        ),
    };
    cases.push(case_record(
        "composed-scalar-2d-custom-exploding-keep-highest",
        "finite_expression",
        json!({"source":scalar_source}),
        scalar_limits,
        None,
        scalar_outcome,
        &scalar_times,
    ));

    let exploding_die = ExplodingStandardDie::new(2)?;
    let point_limits = default_limits;
    let (point_times, point_result) = sample(
        || exploding_die.probability_of(257, point_limits, ProbabilityControl::default()),
        require_success,
    )?;
    let point_probability = point_result?;
    let (point_minimum, point_maximum) = exploding_die.range();
    cases.push(case_record(
        "exploding-d2-point-257",
        "exploding_die_probability_of",
        json!({"sides":2,"outcome":257}),
        point_limits,
        None,
        json!({
            "kind":"analytical_probability",
            "range":{"minimum":point_minimum.to_string(),"maximum":point_maximum.map(|value| value.to_string())},
            "value":fraction(&point_probability),
            "usage":"not exposed by this public query"
        }),
        &point_times,
    ));

    let mut profile_builder = ProfileBuilder::new("probability.benchmark", "ordered-2d32", 1)?;
    let sample_id = profile_builder.add_sample("faces", fdn::parse("2d32")?)?;
    profile_builder.add_output(
        "first_face",
        ValueRef::SampleIndex {
            sample: sample_id,
            index: 0,
        },
    )?;
    profile_builder.add_output(
        "second_face",
        ValueRef::SampleIndex {
            sample: sample_id,
            index: 1,
        },
    )?;
    let ordered_profile = profile_builder.build()?;
    let ordered_outputs = [
        ordered_profile.output_id(0).expect("first output exists"),
        ordered_profile.output_id(1).expect("second output exists"),
    ];
    let profile_preflight_limits = fourfaam_dice_engine::fdn::profile::PreflightLimits::default();
    let profile_limits = default_limits;
    let (profile_times, profile_result) = sample(
        || {
            finite_profile(
                &ordered_profile,
                &[],
                &ordered_outputs,
                profile_preflight_limits,
                profile_limits,
                ProbabilityControl::default(),
            )
        },
        require_success,
    )?;
    let profile_pmf = profile_result?;
    let profile_rows = profile_pmf.rows().len();
    assert_eq!(profile_rows, 1_024, "ordered 2d32 profile histories");
    cases.push(case_record(
        "ordered-two-output-profile-2d32",
        "finite_profile",
        json!({"sample":"2d32","outputs":["first_face","second_face"]}),
        profile_limits,
        Some(profile_pmf.usage()),
        json!({
            "kind":"finite_profile_pmf",
            "row_count":profile_rows,
            "output_arity":2,
            "failure_mass":fraction(profile_pmf.failure_mass())
        }),
        &profile_times,
    ));

    let td14_profile = standard_profile()?;
    let td14_options = FourFaam6Options::new(14);
    let td14_percentages = OutcomePercentages::default();
    let statistics_limits = default_limits;
    let (statistics_times, statistics_result) = sample(
        || {
            fourfaam6_statistics(
                &td14_profile,
                td14_options,
                &td14_percentages,
                statistics_limits,
                ProbabilityControl::default(),
            )
        },
        require_success,
    )?;
    let statistics = statistics_result?;
    cases.push(case_record(
        "default-td14-typed-statistics",
        "fourfaam6_statistics",
        json!({
            "target_difficulty":14,
            "modifiers":[],
            "advantage_sources":[],
            "independent_shifts":[],
            "natural_criticals_enabled":true,
            "combined_shift_limit":null,
            "percentages":"default"
        }),
        statistics_limits,
        Some(statistics.usage()),
        json!({
            "kind":"fourfaam6_statistics",
            "joint_shape":[3,8],
            "natural_shape":[3],
            "initial_shape":[8],
            "final_shape":[8],
            "failure_mass":fraction(statistics.failure_mass()),
            "expected_direct_percentage":fraction(statistics.expected_direct_percentage()),
            "expected_saving_throw_percentage":fraction(statistics.expected_saving_throw_percentage()),
            "typed_axes":{
                "natural":["none","failure","success"],
                "roller_tiers":["critical_failure","negative_failure","neutral_failure","positive_failure","negative_success","neutral_success","positive_success","critical_success"]
            }
        }),
        &statistics_times,
    ));

    let cap_limits = ProbabilityLimits {
        max_distribution_entries: Some(0),
        ..default_limits
    };
    let (cap_times, cap_result) = sample(
        || standard_dice(2, 6, cap_limits, ProbabilityControl::default()),
        require_distribution_entry_cap,
    )?;
    let cap = match cap_result {
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit,
            attempted,
        }) => json!({
            "kind":"cap_rejection",
            "resource":"distribution_entries",
            "limit":limit,
            "attempted":attempted
        }),
        other => {
            return Err(
                format!("expected a distribution-entry cap rejection, got {other:?}").into(),
            );
        }
    };
    cases.push(case_record(
        "standard-2d6-zero-distribution-entry-cap",
        "standard_dice",
        json!({"count":2,"sides":6}),
        cap_limits,
        None,
        cap,
        &cap_times,
    ));

    let report = json!({
        "benchmark_version":1,
        "clock":"std::time::Instant elapsed nanoseconds",
        "warmup_runs":WARMUP_RUNS,
        "measured_runs":MEASURED_RUNS,
        "timing_summary":"minimum, median, maximum; setup and reporting excluded",
        "cases":cases
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn sample<T, F, V>(mut solve: F, validate: V) -> Result<(Vec<u128>, T), Box<dyn Error>>
where
    F: FnMut() -> T,
    V: Fn(&T) -> Result<(), Box<dyn Error>>,
{
    for _ in 0..WARMUP_RUNS {
        let result = solve();
        validate(&result)?;
        black_box(result);
    }

    let mut elapsed_ns = Vec::with_capacity(MEASURED_RUNS);
    let mut last = None;
    for _ in 0..MEASURED_RUNS {
        let start = Instant::now();
        let result = black_box(solve());
        let elapsed = start.elapsed().as_nanos();
        validate(&result)?;
        elapsed_ns.push(elapsed);
        last = Some(result);
    }
    Ok((
        elapsed_ns,
        last.expect("at least one measured call is configured"),
    ))
}

fn require_success<T>(result: &Result<T, ProbabilityError>) -> Result<(), Box<dyn Error>> {
    match result {
        Ok(_) => Ok(()),
        Err(error) => Err(Box::new(*error)),
    }
}

fn require_composed_scalar_rejection<T>(
    result: &Result<T, ProbabilityError>,
) -> Result<(), Box<dyn Error>> {
    match result {
        Err(ProbabilityError::Unsupported {
            capability: "finite FDN pool modifiers",
            reason: "unbounded explosions do not compose with finite pool modifiers",
        }) => Ok(()),
        Err(error) => Err(format!(
            "expected the documented composed-scalar unsupported result, got {error:?}"
        )
        .into()),
        Ok(_) => Err("expected composed-scalar unsupported result, but solver succeeded".into()),
    }
}

fn require_distribution_entry_cap<T>(
    result: &Result<T, ProbabilityError>,
) -> Result<(), Box<dyn Error>> {
    match result {
        Err(ProbabilityError::BudgetExceeded {
            resource: ProbabilityResource::DistributionEntries,
            limit: 0,
            attempted,
        }) if *attempted > 0 => Ok(()),
        Err(error) => Err(format!("expected distribution-entry cap (resource distribution_entries, limit 0, positive attempted count), got {error:?}").into()),
        Ok(_) => Err("expected distribution-entry cap, but solver succeeded".into()),
    }
}

fn case_record(
    id: &str,
    operation: &str,
    definition: Value,
    limits: ProbabilityLimits,
    usage: Option<fourfaam_dice_engine::probability::ProbabilityUsage>,
    outcome: Value,
    elapsed_ns: &[u128],
) -> Value {
    json!({
        "id":id,
        "operation":operation,
        "definition":definition,
        "limits":limits_json(limits),
        "public_usage":usage.map(usage_json),
        "outcome":outcome,
        "timing_ns":timing_summary(elapsed_ns)
    })
}

fn limits_json(limits: ProbabilityLimits) -> Value {
    json!({
        "max_distribution_entries":limits.max_distribution_entries,
        "max_intermediate_states":limits.max_intermediate_states,
        "max_elementary_operations":limits.max_elementary_operations,
        "max_numerator_denominator_bits":limits.max_numerator_denominator_bits,
        "max_estimated_memory_bytes":limits.max_estimated_memory_bytes,
        "max_elapsed_ns":limits.max_elapsed.map(|duration| duration.as_nanos().to_string())
    })
}

fn usage_json(usage: fourfaam_dice_engine::probability::ProbabilityUsage) -> Value {
    json!({
        "peak_distribution_entries":usage.peak_distribution_entries,
        "peak_intermediate_states":usage.peak_intermediate_states,
        "elementary_operations":usage.elementary_operations,
        "peak_estimated_memory_bytes":usage.peak_estimated_memory_bytes
    })
}

fn fraction(value: &fourfaam_dice_engine::probability::ExactProbability) -> Value {
    json!({
        "numerator":value.numer().to_string(),
        "denominator":value.denom().to_string()
    })
}

fn timing_summary(elapsed_ns: &[u128]) -> Value {
    let mut sorted = elapsed_ns.to_vec();
    sorted.sort_unstable();
    json!({
        "unit":"ns",
        "min":sorted[0],
        "median":sorted[sorted.len() / 2],
        "max":sorted[sorted.len() - 1]
    })
}
