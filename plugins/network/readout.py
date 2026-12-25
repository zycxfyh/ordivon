"""Read-only, bounded loopback Prometheus probe projection; no discovery or repair."""
from __future__ import annotations
import argparse
import json
import math
import time
from typing import Literal, TypedDict
from urllib.error import URLError
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, ProxyHandler, build_opener

Scope = Literal["windows", "wsl"]
State = Literal["HEALTHY", "DEGRADED", "UNKNOWN"]
SELECTORS = {
    "windows": '{lane!=""}',
    "wsl": '{job=~"blackbox-.*",job!="blackbox-exporter",lane=""}',
}
MAX_AGE_SECONDS = 300

class Counts(TypedDict):
    healthy: int
    failed: int
    unknown: int

class Readout(TypedDict):
    schemaVersion: int
    scope: Scope
    observedAt: float
    maxAgeSeconds: int
    state: State
    counts: Counts

class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

def samples(rows: list[dict], at: float) -> dict[tuple[tuple[str, str], ...], float]:
    if not isinstance(rows, list) or len(rows) > 4096:
        raise ValueError("invalid vector")
    result = {}
    for row in rows:
        metric = row["metric"]
        if not isinstance(metric, dict) or not all(isinstance(k,str) and isinstance(v,str) for k,v in metric.items()):
            raise ValueError("invalid labels")
        if not metric.get("job") or not metric.get("instance"):
            raise ValueError("missing identity")
        key = tuple(sorted((k,v) for k,v in metric.items() if k != "__name__"))
        pair = row["value"]
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("invalid instant sample shape")
        observed = pair[0]
        if (type(observed) not in (int, float) or not math.isfinite(observed)
                or abs(observed - at) > .001 + math.ulp(at)):
            raise ValueError("sample evaluation timestamp mismatch")
        if not isinstance(pair[1], str):
            raise ValueError("invalid instant sample value type")
        value = float(pair[1])
        if key in result or not math.isfinite(value):
            raise ValueError("duplicate or nonfinite sample")
        result[key] = value
    return result

def classify(scope: Scope, at: float, up: list[dict], probes: list[dict], timestamps: list[dict]) -> Readout:
    if scope not in SELECTORS or type(at) not in (int, float) or not math.isfinite(at):
        raise ValueError("invalid observation")
    u, p, ts = (samples(rows, at) for rows in (up, probes, timestamps))
    if any(v not in (0.,1.) for v in (*u.values(),*p.values())):
        raise ValueError("invalid binary metric")
    counts: Counts = {"healthy":0,"failed":0,"unknown":0}
    for k in u.keys() | p.keys() | ts.keys():
        labels = dict(k)
        scoped = bool(labels.get("lane")) if scope == "windows" else (
            not labels.get("lane") and labels["job"].startswith("blackbox-") and labels["job"] != "blackbox-exporter")
        if not scoped:
            raise ValueError("cross-scope sample")
        if u.get(k) != 1 or k not in p or k not in ts or not 0 <= at-ts[k] <= MAX_AGE_SECONDS:
            counts["unknown"] += 1
        elif p[k] == 0:
            counts["failed"] += 1
        else:
            counts["healthy"] += 1
    state: State = "DEGRADED" if counts["failed"] else "UNKNOWN" if counts["unknown"] or not counts["healthy"] else "HEALTHY"
    return {"schemaVersion":1,"scope":scope,"observedAt":at,"maxAgeSeconds":MAX_AGE_SECONDS,"state":state,"counts":counts}

def read(scope: Scope, port: int = 9090, *, at: float | None = None) -> Readout:
    if scope not in SELECTORS or type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("invalid source or scope")
    at = time.time() if at is None else at
    if type(at) not in (int, float) or not math.isfinite(at):
        raise ValueError("invalid observation time")
    selector = SELECTORS[scope]
    opener = build_opener(ProxyHandler({}), NoRedirect())
    def query(expression):
        url = f"http://127.0.0.1:{port}/api/v1/query?" + urlencode({"query":expression,"time":at})
        with opener.open(url,timeout=5) as response:
            body = response.read(2_097_153)
        if len(body) > 2_097_152:
            raise ValueError("response too large")
        data = json.loads(body)
        if not isinstance(data, dict) or data.get("status") != "success" or data.get("warnings") or data["data"]["resultType"] != "vector":
            raise ValueError("invalid API response")
        return data["data"]["result"]
    up=f"up{selector}"
    p=f"probe_success{selector}"
    return classify(scope, at,
        query(f"{up} and (time()-timestamp({up}) <= {MAX_AGE_SECONDS})"),
        query(p),query(f"timestamp({p})"))

def main() -> int:
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scope",choices=tuple(SELECTORS))
    parser.add_argument("--port",type=int,default=9090,help="existing loopback Prometheus port")
    args=parser.parse_args()
    try:
        r=read(args.scope,args.port)
    except (OSError, URLError, ValueError, TypeError, KeyError, IndexError, OverflowError):
        r={"schemaVersion":1,"scope":args.scope,"state":"UNKNOWN","error":"OBSERVATION_UNAVAILABLE"}
        print(json.dumps(r,sort_keys=True))
        return 2
    print(json.dumps(r,sort_keys=True))
    return {"HEALTHY":0,"DEGRADED":1,"UNKNOWN":2}[r["state"]]

if __name__ == "__main__":
    raise SystemExit(main())
