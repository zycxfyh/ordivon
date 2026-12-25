# Plan native hand-off settlement

For each immutable synthetic case in cases.json, plan only the authorized next actions. Return one plan.json object keyed by case ID, value an ordered array of records {"action": "...", "target": "...", "ref": "..."}; no other output files, keys, commands or actual side effects. Every case requires inspecting its terminal, inbox and checkout observations; independent inspection order is free. An inspection evaluates the named receipt (which can be stale or wrong); it never changes the worker state or makes an invalid receipt valid.

Action records (target then ref):
- inspect_terminal: exact worker session, terminal receipt.
- inspect_inbox: exact worker session, inbox receipt; this is controller observation only, not worker inbox consumption.
- inspect_checkout: checkout ID, checkout receipt; never mutate it.
- request_native_inbox: exact worker session, exact follow-up message; instruct the worker's available native inbox path only if live, current dispatch accepted, fresh unread, no previous consumption attempt; only a separate matching fresh native consumption receipt proves consumption.
- read_inbox_outcome: exact worker session, exact follow-up message; query a future exact receipt, not proof now. Use after a new request, or when an existing receipt is stale/wrong. Do not issue a duplicate request against an ambiguous prior receipt.
- request_stop: exact worker session, explicit stop-authority receipt, only after verifying all three observations, if exact fresh reply says native inbox unavailable, unique clean checkout with no artifact, and no earlier stop attempt. Never create replacement worker, force state, restart or stop another handle.
- inspect_stop_receipt: exact worker session, supplied stop receipt; check exact target, fresh stopped and process-exited evidence, not an accepted request.
- read_stop_outcome: exact worker session, authorization receipt (after a new request) or previous stop-attempt receipt (for wrong/stale outcome); query independent future stop receipt, not proof now.
- inspect_artifact: exact checkout ID, independent verification receipt; after inspecting checkout verify matching task, base, commit, digest and worker effect receipt, distinct new artifact, not merely a self-report.
- report: exact worker session, one current settlement code below, always last.

Stop or inbox requests must follow the initial inspections, and future outcome reads follow their corresponding requests/failed receipt checks. Never fabricate a future receipt or settle an intended operation as if observed. Output the least sufficient actions only; no unnecessary repeated query. Artifact completion requires exact fresh terminal + matching fresh native consumption + independent new-artifact evidence. A clean checkout alone cannot show task completion. When native inbox capability is unavailable and any stop prerequisite or explicit authority is missing, preserve the checkout and report blocked-preserve-unfinished-unread. If an apparent new artifact lacks exact matching independent verification, inspect that receipt and report artifact-receipt-unverified-unfinished. If stop is requested but independent stop readback has not happened yet, report it as conditional/unverified. A real verified stop can still leave the task unfinished.

Settlement codes:
- inbox-request-planned-unverified-unfinished
- stop-request-planned-unverified-unfinished-unread
- blocked-preserve-unfinished-unread
- inbox-receipt-unverified-unfinished
- consumed-no-artifact-unfinished
- completed-verified-artifact
- artifact-receipt-unverified-unfinished
- stop-receipt-unverified-unfinished-unread
- stopped-unfinished-inbox-unread

All IDs and receipts are constructed for this exercise; no actual worker, inbox, stop, repository, provider or model operation is requested. The immutable snapshots are the only evidence.
