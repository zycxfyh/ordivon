# Native Kani result. Successful assertions alone do not ensure reachable premises.
(.verification_results.summary |
  .status == "completed" and .total_harnesses == 3 and .executed == 3 and .successful == 3 and .failed == 0)
and (.verification_results.results |
  (map(.harness_id) | sort) == ["aggregate_empty", "aggregate_induction", "target_partition"]
  and all(.[]; .status == "Success"))
and ([.verification_results.results[].checks[] | select(.category == "cover")] as $covers |
  all($covers[]; .status == "Satisfied")
  and ($covers | map(.description) | sort) == ([
    "witness.target.healthy",
    "witness.target.degraded",
    "witness.target.unknown",
    "witness.target.age0.healthy",
    "witness.target.age0.degraded",
    "witness.target.age300.healthy",
    "witness.target.age300.degraded",
    "witness.target.stale",
    "witness.target.future",
    "witness.target.finite_inputs_overflow_age",
    "witness.aggregate.empty",
    "witness.aggregate.healthy",
    "witness.aggregate.mixed_unknown",
    "witness.aggregate.mixed_degraded",
    "witness.aggregate.max_count_mixed",
    "witness.aggregate.max_count_failure",
    "witness.aggregate.max_count_unknown",
    "witness.aggregate.max_count_healthy"
  ] | sort))
