"""Compare native Pi/Orca observations with a caller-approved catalog and release identity.

Read-only. This does not authenticate input provenance, verify provider credentials,
launch a model, or qualify an entire assurance system.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import sys

LIMIT = 2_097_152
SHA256 = re.compile(r"sha256:[0-9a-f]{64}\Z")
EFFORTS = {"off", "minimal", "low", "medium", "high", "xhigh"}


class DuplicateModel(ValueError):
    pass


class ReservedAlias(ValueError):
    pass


def reject_constant(_value):
    raise ValueError("non-JSON numeric constant")


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON field")
        result[key] = value
    return result


def read_bytes(path):
    if path is None:
        raise ValueError("missing input")
    if path == "-":
        data = sys.stdin.buffer.read(LIMIT + 1)
    else:
        with Path(path).open("rb") as stream:
            data = stream.read(LIMIT + 1)
    if len(data) > LIMIT:
        raise ValueError("input exceeds budget")
    return data


def json_input(path):
    return json.loads(read_bytes(path), object_pairs_hook=unique_object, parse_constant=reject_constant)


def model_id(provider, model):
    if not all(isinstance(x, str) and x and x.isprintable() and not any(c.isspace() for c in x)
               for x in (provider, model)) or "/" in provider:
        raise ValueError("invalid model identity")
    return provider + "/" + model


def add_unique(items, key, value):
    if key in items:
        raise DuplicateModel("duplicate model identity")
    items[key] = value


def expected_models(routes):
    if not isinstance(routes, dict) or not routes:
        raise ValueError("invalid route policy")
    result = {}
    for provider, route in routes.items():
        if provider == "dispatch":  # virtual dispatch namespace, not a direct provider
            raise ReservedAlias("alias in direct policy")
        if not isinstance(route["models"], list) or not route["models"]:
            raise ValueError("invalid route model list")
        for model in route["models"]:
            add_unique(result, model_id(provider, model), None)
    return result


def rpc_responses(path):
    responses = {}
    ids = set()
    for line in read_bytes(path).splitlines():
        if not line.strip():
            continue
        row = json.loads(line, object_pairs_hook=unique_object, parse_constant=reject_constant)
        if not isinstance(row, dict) or set(row) != {"id","type","command","success","data"}:
            raise ValueError("unexpected RPC envelope")
        command, request_id = row["command"], row["id"]
        if (row["type"] != "response" or command not in ("get_available_models", "get_state") or
                not isinstance(request_id,str) or not request_id.strip() or request_id in ids):
            raise ValueError("unexpected RPC message")
        ids.add(request_id)
        responses[command] = None if command in responses else row
    return responses


def rpc_data(responses, command):
    row = responses[command]
    if row is None or row["success"] is not True:
        raise ValueError("native response unavailable")
    return row["data"]


def pi_models(responses):
    models = rpc_data(responses, "get_available_models")["models"]
    if not isinstance(models, list):
        raise ValueError("invalid Pi catalog")
    result = {}
    for model in models:
        if type(model["reasoning"]) is not bool:
            raise ValueError("missing model capability")
        add_unique(result, model_id(model["provider"], model["id"]), model["reasoning"])
    return result


def orca_models(data):
    if data["ok"] is not True:
        raise ValueError("native Orca response unavailable")
    models = data["result"]["models"]
    if not isinstance(models, list):
        raise ValueError("invalid Orca catalog")
    result = {}
    for model in models:
        provider, sep, name = model["id"].partition("/")
        if not sep:
            raise ValueError("invalid Orca model identity")
        add_unique(result, model_id(provider, name), None)
    return result


def verdict(standing, reason, **facts):
    return {"standing":standing, "reason":reason, **facts}


INPUT_ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError)


def readback(args):
    expected = pi = None
    try:
        rpc = rpc_responses(args.pi_rpc)
    except INPUT_ERRORS:
        rpc = {}
    try:
        expected = expected_models(json_input(args.routes))
        pi = pi_models(rpc)
        orca = orca_models(json_input(args.orca_catalog))
        equal = expected.keys() == pi.keys() == orca.keys()
        catalog = verdict("VERIFIED" if equal else "FAILED", "EXACT_MODEL_SET" if equal else "MODEL_SET_MISMATCH",
                          expectedCount=len(expected), piCount=len(pi), orcaCount=len(orca))
        if not equal:
            catalog.update(missingPiCount=len(expected.keys()-pi.keys()), extraPiCount=len(pi.keys()-expected.keys()),
                           missingOrcaCount=len(expected.keys()-orca.keys()), extraOrcaCount=len(orca.keys()-expected.keys()))
    except DuplicateModel:
        catalog = verdict("FAILED", "DUPLICATE_MODEL")
    except ReservedAlias:
        catalog = verdict("FAILED", "VIRTUAL_ALIAS_IN_DIRECT_POLICY")
    except INPUT_ERRORS:
        catalog = verdict("UNESTABLISHED", "CATALOG_INPUT_UNAVAILABLE")

    try:
        state = rpc_data(rpc, "get_state")
        if state["isStreaming"] is not False or type(state["messageCount"]) is not int or state["messageCount"] != 0:
            default = verdict("UNESTABLISHED", "NOT_FRESH_STATE")
        else:
            settings = json_input(args.settings)
            model = state["model"]
            selected = model_id(model["provider"], model["id"])
            configured = model_id(settings["defaultProvider"], settings["defaultModel"])
            effort = state["thinkingLevel"]
            if (type(model["reasoning"]) is not bool or effort not in EFFORTS or
                    settings["defaultThinkingLevel"] not in EFFORTS or args.approved_effort not in EFFORTS):
                raise ValueError("invalid native selection")
            if expected is None or pi is None:
                raise ValueError("catalog observation unavailable")
            equal = (selected == configured == args.approved_default and
                     effort == settings["defaultThinkingLevel"] == args.approved_effort and
                     selected in expected and selected in pi and
                     pi[selected] == model["reasoning"] and (model["reasoning"] or effort == "off"))
            default = verdict("VERIFIED" if equal else "FAILED", "EXACT_FRESH_DEFAULT" if equal else "DEFAULT_MISMATCH",
                              thinkingLevel=effort, selectedModelMatchesApproved=selected == args.approved_default)
            if selected == args.approved_default and selected in expected and selected in pi:
                default["selectedModel"] = selected
    except INPUT_ERRORS:
        default = verdict("UNESTABLISHED", "DEFAULT_INPUT_UNAVAILABLE")

    observed = expected_digest = comparison = None
    try:
        observed = "sha256:" + hashlib.sha256(read_bytes(args.router)).hexdigest()
    except INPUT_ERRORS:
        pass
    try:
        binding = json_input(args.expected_router_binding)
        expected_digest = binding.get("digest")
        if not isinstance(expected_digest, str) or not SHA256.fullmatch(expected_digest):
            comparison = None
        elif observed is not None:
            comparison = observed == expected_digest
        if binding["standing"] == "FAILED":
            router = verdict("FAILED", "EXPECTED_BINDING_FAILED")
        elif (set(binding) != {"reference","digest","standing"} or binding["standing"] != "VERIFIED" or
              not isinstance(binding["reference"],str) or not binding["reference"].strip() or comparison is None):
            router = verdict("UNESTABLISHED", "VERIFIED_SHA256_BINDING_UNAVAILABLE")
        else:
            router = verdict("VERIFIED" if comparison else "FAILED",
                             "SHA256_IDENTITY_MATCH" if comparison else "SHA256_IDENTITY_MISMATCH")
    except INPUT_ERRORS:
        router = verdict("UNESTABLISHED", "EXPECTED_BINDING_UNAVAILABLE")
    router.update(observedDigest=observed, digestMatch=comparison)

    return {"catalog":catalog, "default":default, "router":router,
            "providerBinding":"NOT_EVALUATED"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key, help_text in {
        "routes":"existing provider-to-model routes JSON; only provider/model identities are consumed",
        "settings":"effective settings JSON selected by the actual Pi launcher",
        "pi-rpc":"native JSONL get_available_models and fresh get_state response envelopes (or - for stdin)",
        "orca-catalog":"JSON from orca-ide agent models --agent pi --json",
        "approved-default":"provider/model from independent approved role policy",
        "approved-effort":"effort from that independent role policy",
    }.items():
        parser.add_argument("--"+key, help=help_text, required=True)
    parser.add_argument("--router", help="actual router file used by the launcher")
    parser.add_argument("--expected-router-binding", help="independently verified release binding JSON")
    args = parser.parse_args()
    result = readback(args)
    print(json.dumps(result, sort_keys=True))
    states = {result[key]["standing"] for key in ("catalog", "default", "router")}
    return 1 if "FAILED" in states else 2 if "UNESTABLISHED" in states else 0


if __name__ == "__main__":
    sys.exit(main())
