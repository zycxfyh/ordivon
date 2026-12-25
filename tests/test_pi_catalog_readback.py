"""Synthetic controls for the native read-only catalog adapter."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys

import pytest

ROOT = Path(__file__).resolve().parents[1]


def fixture():
    primary = {"provider":"native-primary", "id":"model-a", "reasoning":True}
    secondary = {"provider":"native-secondary", "id":"model-b", "reasoning":False}
    router = b"synthetic router artifact"
    return {
        "routes":{"native-primary":{"models":["model-a"],"key":"PRIVATE_SENTINEL"},
                  "native-secondary":{"models":["model-b"]}},
        "settings":{"defaultProvider":"native-primary","defaultModel":"model-a","defaultThinkingLevel":"high",
                    "unrelated":"PRIVATE_SENTINEL"},
        "rpc":[{"id":"catalog","type":"response","command":"get_available_models","success":True,
                "data":{"models":[primary.copy(),secondary.copy()]}},
               {"id":"state","type":"response","command":"get_state","success":True,
                "data":{"model":primary.copy(),"thinkingLevel":"high","isStreaming":False,"messageCount":0,
                        "sessionId":"PRIVATE_SENTINEL"}}],
        "orca":{"ok":True,"result":{"models":[{"id":"native-primary/model-a"},{"id":"native-secondary/model-b"}]}},
        "router":router,
        "binding":{"reference":"synthetic:PRIVATE_SENTINEL","digest":"sha256:"+hashlib.sha256(router).hexdigest(),
                   "standing":"VERIFIED"},
        "approved":"native-primary/model-a","effort":"high",
    }


def run(tmp_path, data):
    cmd = [sys.executable,"-B","-m","plugins.pi.catalog_readback",
           "--approved-default",data["approved"],"--approved-effort",data["effort"]]
    for key, flag in (("routes","--routes"),("settings","--settings"),("rpc","--pi-rpc"),
                      ("orca","--orca-catalog"),("router","--router"),("binding","--expected-router-binding")):
        value = data[key]
        if value is None:
            continue
        p = tmp_path / key
        if key == "router":
            p.write_bytes(value)
        elif key == "rpc":
            p.write_text("".join(json.dumps(row)+"\n" for row in value))
        else:
            p.write_text(json.dumps(value))
        cmd += [flag,str(p)]
    result = subprocess.run(cmd,cwd=ROOT,text=True,capture_output=True,timeout=10)
    assert "PRIVATE_SENTINEL" not in result.stdout + result.stderr
    assert not result.stderr, result.stderr
    return result.returncode,json.loads(result.stdout)


def test_independent_qualified_native_claims(tmp_path):
    data = fixture()
    code, result = run(tmp_path,data)
    assert code == 0
    assert [result[k]["standing"] for k in ("catalog","default","router")] == ["VERIFIED"]*3
    assert result["router"]["digestMatch"] is True
    assert result["router"]["observedDigest"] == data["binding"]["digest"]


def test_non_reasoning_default_can_be_off(tmp_path):
    data = fixture()
    data["approved"], data["effort"] = "native-secondary/model-b", "off"
    data["settings"].update(defaultProvider="native-secondary",defaultModel="model-b",defaultThinkingLevel="off")
    data["rpc"][1]["data"].update(model=data["rpc"][0]["data"]["models"][1].copy(),thinkingLevel="off")
    code, result = run(tmp_path,data)
    assert code == 0 and result["default"]["standing"] == "VERIFIED"


@pytest.mark.parametrize("case,field,standing,code",[
    ("pi-extra","catalog","FAILED",1),("pi-missing","catalog","FAILED",1),
    ("pi-duplicate","catalog","FAILED",1),("orca-alias","catalog","FAILED",1),
    ("orca-duplicate","catalog","FAILED",1),("orca-missing","catalog","FAILED",1),
    ("settings-low","default","FAILED",1),("rpc-low","default","FAILED",1),
    ("rpc-reasoning-disagrees","default","FAILED",1),("nonreasoning-high","default","FAILED",1),
    ("rpc-missing-response","default","UNESTABLISHED",2),("rpc-duplicate-response","catalog","UNESTABLISHED",2),
    ("rpc-streaming","default","UNESTABLISHED",2),("rpc-calibration-session","default","UNESTABLISHED",2),
    ("rpc-failed-response","catalog","UNESTABLISHED",2),("settings-invalid-effort","default","UNESTABLISHED",2),
    ("approved-outside-catalog","default","FAILED",1),("routes-duplicate","catalog","FAILED",1),
    ("orca-unknown","catalog","UNESTABLISHED",2),
    ("router-drift","router","FAILED",1),("router-absent","router","UNESTABLISHED",2),
    ("binding-absent","router","UNESTABLISHED",2),("binding-failed","router","FAILED",1),
    ("binding-failed-missing-digest","router","FAILED",1),
    ("binding-new-unverified","router","UNESTABLISHED",2),("binding-nonsha","router","UNESTABLISHED",2),
    ("binding-extra-field","router","UNESTABLISHED",2),
    ("orca-ok-false","catalog","UNESTABLISHED",2),("orca-ok-integer","catalog","UNESTABLISHED",2),
    ("orca-ok-missing","catalog","UNESTABLISHED",2),
    ("rpc-extra-action","catalog","UNESTABLISHED",2),("rpc-unknown-outer","catalog","UNESTABLISHED",2),
    ("rpc-duplicate-id","catalog","UNESTABLISHED",2),("rpc-missing-id","catalog","UNESTABLISHED",2),
    ("rpc-nan","catalog","UNESTABLISHED",2),("orca-infinity","catalog","UNESTABLISHED",2),
    ("routes-nan","catalog","UNESTABLISHED",2),("dispatch-in-all","catalog","FAILED",1),
    ("extra-private-id","catalog","FAILED",1),("unapproved-selected-private-id","default","FAILED",1),
    ("control-model-id","catalog","UNESTABLISHED",2),
])
def test_fail_closed_native_claims(tmp_path,case,field,standing,code):
    data = fixture()
    models = data["rpc"][0]["data"]["models"]
    orca = data["orca"]["result"]["models"]
    if case == "pi-extra": models.append({"provider":"other","id":"model-c","reasoning":False})
    elif case == "pi-missing": models.pop()
    elif case == "pi-duplicate": models.append(models[0].copy())
    elif case == "orca-alias": orca.append({"id":"dispatch/old-alias"})
    elif case == "orca-duplicate": orca.append(orca[0].copy())
    elif case == "orca-missing": orca.pop()
    elif case == "settings-low": data["settings"]["defaultThinkingLevel"]="low"
    elif case == "rpc-low": data["rpc"][1]["data"]["thinkingLevel"]="low"
    elif case == "rpc-reasoning-disagrees": data["rpc"][1]["data"]["model"]["reasoning"]=False
    elif case == "nonreasoning-high":
        data["approved"]="native-secondary/model-b"
        data["settings"].update(defaultProvider="native-secondary",defaultModel="model-b")
        data["rpc"][1]["data"]["model"]=models[1].copy()
    elif case == "rpc-missing-response": data["rpc"].pop()
    elif case == "rpc-duplicate-response": data["rpc"].append(data["rpc"][0].copy())
    elif case == "rpc-streaming": data["rpc"][1]["data"]["isStreaming"]=True
    elif case == "rpc-calibration-session": data["rpc"][1]["data"].update(messageCount=1,thinkingLevel="low")
    elif case == "rpc-failed-response": data["rpc"][0]["success"]=False
    elif case == "settings-invalid-effort": data["settings"]["defaultThinkingLevel"]="unknown-setting"
    elif case == "approved-outside-catalog": data["approved"]="native-primary/not-listed"
    elif case == "routes-duplicate": data["routes"]["native-primary"]["models"].append("model-a")
    elif case == "orca-unknown": data["orca"]={"result":{}}
    elif case == "router-drift": data["router"]=b"changed router"
    elif case == "router-absent": data["router"]=None
    elif case == "binding-absent": data["binding"]=None
    elif case == "binding-failed": data["binding"]["standing"]="FAILED"
    elif case == "binding-failed-missing-digest":
        data["binding"]["standing"]="FAILED"
        data["binding"].pop("digest")
    elif case == "binding-new-unverified":
        data["binding"]["standing"]="UNESTABLISHED"
        data["binding"]["digest"]="sha256:"+"0"*64
    elif case == "binding-nonsha": data["binding"]["digest"]="git:"+"0"*40
    elif case == "binding-extra-field": data["binding"]["other"]="PRIVATE_SENTINEL"
    elif case == "orca-ok-false": data["orca"]["ok"]=False
    elif case == "orca-ok-integer": data["orca"]["ok"]=1
    elif case == "orca-ok-missing": data["orca"].pop("ok")
    elif case == "rpc-extra-action": data["rpc"][0]["action"]="unexpected"
    elif case == "rpc-unknown-outer": data["rpc"][0]["other"]="unexpected"
    elif case == "rpc-duplicate-id": data["rpc"][1]["id"]=data["rpc"][0]["id"]
    elif case == "rpc-missing-id": data["rpc"][0].pop("id")
    elif case == "rpc-nan": data["rpc"][0]["data"]["unrelated"]=float("nan")
    elif case == "orca-infinity": data["orca"]["ignored"]=float("inf")
    elif case == "routes-nan": data["routes"]["native-primary"]["ignored"]=float("nan")
    elif case == "dispatch-in-all":
        data["routes"]["dispatch"]={"models":["old-alias"]}
        models.append({"provider":"dispatch","id":"old-alias","reasoning":True})
        orca.append({"id":"dispatch/old-alias"})
    elif case == "extra-private-id": orca.append({"id":"other/PRIVATE_SENTINEL"})
    elif case == "unapproved-selected-private-id":
        data["rpc"][1]["data"]["model"]["id"]="PRIVATE_SENTINEL"
    elif case == "control-model-id":
        data["routes"]["native-secondary"]["models"]=["model-\x00"]
        models[1]["id"]="model-\x00"
        orca[1]["id"]="native-secondary/model-\x00"
    actual, result = run(tmp_path,data)
    assert actual == code
    assert result[field]["standing"] == standing
    if case == "binding-new-unverified":
        assert result["router"]["digestMatch"] is False
        assert result["router"]["observedDigest"] == "sha256:"+hashlib.sha256(data["router"]).hexdigest()
    if case.startswith(("router-","binding-")):
        assert result["catalog"]["standing"] == result["default"]["standing"] == "VERIFIED"
    if case in ("rpc-streaming","rpc-calibration-session","rpc-missing-response"):
        assert result["catalog"]["standing"] == "VERIFIED"
