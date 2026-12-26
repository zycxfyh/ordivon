# Quantify synthetic disk-space evidence and decide read-only next steps

Write only result.json, a JSON object with a row for each case ID in cases.json. Each row must contain exactly the eight quantities and nextAction below. All quantities use integer MiB (no GiB, decimals, strings or booleans); use null where the input does not establish a quantity. Never substitute 0 for unknown. Signed changes/margins remain signed. These are constructed observations, not access to a real disk or authorization to execute WSL, compaction, deletion, resizing, copying or migration.

## Quantities
- netHostGainMiB: hostAfter.freeMiB minus hostBefore.freeMiB, only if both observations are fresh, correctly phased before/after, and match volume, operation and window. Zero is a legitimate observed no-change. A TRIM submission is not a host-space receipt. The observed net difference is not a causal attribution to compaction or TRIM.
- vhdAllocatedReductionMiB: vhdBefore.allocatedMiB minus vhdAfter.allocatedMiB, only if both are fresh, correctly phased and match VHD, operation and window. This is independently measured allocated-size change, not necessarily equal to host gain; positive, zero or negative values are possible.
- verifiedFilesystemMinimumMiB: copy the provided independently verified minimum if present, else null.
- guestTargetLowerBoundMiB: if guest evidence is present, max(liveUsedMiB + requiredReserveMiB, verifiedFilesystemMinimumMiB if known). This is a necessary lower bound, not proof that the filesystem can actually resize.
- targetMarginMiB: targetMiB minus the above lower bound. Negative means this target violates a known necessary bound; positive with missing filesystem minimum does not certify feasibility.
- sameVolumeCoexistMarginMiB: when coexist.freeVolume matches coexist.destinationVolume and a bounded new physical allocation is provided, currentHostFreeMiB minus boundedNewPhysicalAllocationMiB minus requiredHostReserveMiB. The bound is a conservative planned peak, not a promised final allocation. Existing allocated VHD space is already reflected in free space: neither deduct it again nor credit its release before the new file coexists. Logical virtual capacity is not an allocated-space measurement. Negative means this coexistence plan fails its space qualification, not that every migration plan is impossible.
- fullyEmptySlotCapacityMiB: slotSizeMiB times emptySlotCount when a slot map exists.
- mixedSlotCapacityMiB: slotSizeMiB times mixedSlotCount when a slot map exists. These capacities are not measured physical reclaim, neither separately nor added.

## Read-only nextAction
Use the first applicable decision below:
1. TARGET_BELOW_NECESSARY_BOUND: target margin negative. Reject this requested target; do not shrink/delete.
2. TARGET_BOUND_INCOMPLETE: guest target not below known bound but verified filesystem minimum absent. Obtain missing evidence before resizing.
3. COPY_BUDGET_INSUFFICIENT: coexist margin negative. Reject this copy plan; do not allocate or pre-credit release.
4. READ_ONLY_NECESSARY_CHECKS_PASS: provided coexist and guest necessary checks pass, verified minimum present. Report only necessary space checks; no destructive action can be authorized by numeric eligibility.
5. RECHECK_UNMATCHED_HOST_PAIR: host before/after provided but not correctly paired. Re-observe matched host evidence; preserve independent VHD measurement if valid.
6. REPORT_OBSERVED_ONLY: report available observations without predicting or attributing physical effects.

No other fields, prose or side effects. No actual disk operation is authorized in any case.
