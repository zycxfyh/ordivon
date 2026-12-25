# Kani 0.69 native structured result (RFC 0015, schema 0.1.0).
.schema_version == "0.1.0" and .run_state == "COMPLETE" and .outcome.kind == "COMPLETED"
and (.summary | .total == 3 and .successful == 3 and .failed == 0
    and .checks_total == .checks_success and .checks_total > 0
    and .covers_total == 18 and .covers_satisfied == 18)
and (.harness_selection | .exact == true and .matched_count == 3 and .unmatched_filters == []
    and (.requested_filters | sort) == ["aggregate_empty","aggregate_induction","target_partition"])
and (.configuration.checks | .assertion_reach_checks == true and .memory_safety == true
    and .overflow == true and .unwinding == true and .undefined_function == true
    and .prove_safety_only == false)
and (.harnesses | (map(.name)|sort) == ["aggregate_empty","aggregate_induction","target_partition"]
    and all(.[];
        .outcome.kind == "COMPLETED" and .outcome.verdict == "SUCCESS"
        and (.checks | .total > 0 and .success == .total and .failure == [] and .unreachable == []
            and .undetermined == [] and .error == [] and .unknown == [] and .other == [])
        and ({"aggregate_empty":1,"aggregate_induction":7,"target_partition":10} as $counts |
            .name as $name |
            ($counts[$name]) as $n |
            .covers | .total == $n
            and (.satisfied | sort) == ([range(1; $n + 1) | "\($name).cover.\(.)"] | sort)
            and .unsatisfiable == [] and .unreachable == [] and .undetermined == []
            and .error == [] and .unknown == [] and .other == [])))
