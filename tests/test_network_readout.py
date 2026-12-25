import importlib.util
from pathlib import Path
import unittest
spec = importlib.util.spec_from_file_location("readout", Path(__file__).parents[1] / "plugins/network/readout.py")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

def sample(instance, value, lane="backup", job="network-test"):
    return {"metric":{"job":job,"instance":instance,"lane":lane},"value":[1000,str(value)]}

class TestReadout(unittest.TestCase):
    def test_probes_red_not_hidden(self):
        ok=[sample("a",1),sample("b",1)]
        self.assertEqual(m.classify("windows",1000,ok,[sample("a",1),sample("b",0)],[sample("a",995),sample("b",995)])["counts"],{"healthy":1,"failed":1,"unknown":0})
    def test_missing_stale_or_scrape_down_is_unknown(self):
        up=[sample("a",1),sample("b",1),sample("c",0)]
        p=[sample("b",1),sample("c",1)]
        t=[sample("b",500),sample("c",999)]
        self.assertEqual(m.classify("windows",1000,up,p,t)["counts"],{"healthy":0,"failed":0,"unknown":3})
    def test_empty_is_not_healthy(self):
        self.assertEqual(m.classify("wsl",1000,[],[],[])["state"],"UNKNOWN")
    def test_malformed_duplicate_and_unknown_values_fail_closed(self):
        for p in ([sample("a","NaN")],[sample("a",1),sample("a",0)]):
            with self.assertRaises(ValueError):
                m.classify("windows",1000,[sample("a",1)],p,[sample("a",999)])
    def test_no_private_instance_in_projection(self):
        r=m.classify("windows",1000,[sample("private",1)],[sample("private",0)],[sample("private",999)])
        self.assertNotIn("private",str(r))

    def test_scope_confusion_fails_closed(self):
        with self.assertRaises(ValueError):
            m.classify("wsl",1000,[sample("a",1)],[],[])
        row=sample("a",1,lane="",job="blackbox-test")
        with self.assertRaises(ValueError):
            m.classify("windows",1000,[row],[],[])

    def test_vector_timestamp_is_bound_to_evaluation(self):
        for timestamp in [None, True, "1000", float("nan"), 999.0]:
            row=sample("a",1)
            row["value"][0]=timestamp
            with self.subTest(timestamp=timestamp):
                with self.assertRaises(ValueError):
                    m.classify("windows",1000,[row],[sample("a",1)],[sample("a",999)])
        for value in [[], [1000], [1000,"1","extra"], "1000", {"0":1000,"1":"1"}]:
            row=sample("a",1)
            row["value"]=value
            with self.subTest(value=value):
                with self.assertRaises(ValueError):
                    m.classify("windows",1000,[row],[sample("a",1)],[sample("a",999)])

    def test_nonobject_api_root_rejected(self):
        from unittest.mock import patch
        import io
        class Opener:
            def open(self,*args,**kwargs):
                return io.BytesIO(b"[]")
        with patch.object(m,"build_opener",return_value=Opener()):
            with self.assertRaises(ValueError):
                m.read("windows",9090,at=1000)

    def test_legal_millisecond_rounding(self):
        rows=[sample("a",1),sample("a",0),sample("a",999)]
        for r in rows:
            r["value"][0]=1000.001
        self.assertEqual(m.classify("windows",1000.0018,*([r] for r in rows))["counts"]["failed"],1)
        rows[2]["value"][0]=1000
        with self.assertRaises(ValueError):
            m.classify("windows",1000.0018,*([r] for r in rows))

    def test_cli_nonobject_root_unknown_exit_2(self):
        from unittest.mock import patch
        from contextlib import redirect_stdout
        import io, json
        class Opener:
            def open(self,*args,**kwargs):
                return io.BytesIO(b"[]")
        output=io.StringIO()
        with patch.object(m,"build_opener",return_value=Opener()), patch("sys.argv",["readout","windows"]), redirect_stdout(output):
            self.assertEqual(m.main(),2)
        self.assertEqual(json.loads(output.getvalue())["state"],"UNKNOWN")

    def test_only_prometheus_numeric_strings_are_allowed(self):
        for bad in (True, False, 1, 0, 1.0, None):
            for which in range(3):
                rows=[sample("a",1),sample("a",1),sample("a",999)]
                rows[which]["value"][1]=bad
                with self.subTest(bad=bad,vector=which), self.assertRaises(ValueError):
                    m.classify("windows",1000,*([r] for r in rows))
        rows=[sample("a",1),sample("a",1),sample("a",999)]
        self.assertEqual(m.classify("windows",1000,*([r] for r in rows))["state"],"HEALTHY")

    def test_cli_boolean_sample_unknown_exit_2(self):
        from unittest.mock import patch
        from contextlib import redirect_stdout
        import io, json
        class Opener:
            def open(self,url,**kwargs):
                from urllib.parse import urlparse, parse_qs
                query=parse_qs(urlparse(url).query)["query"][0]
                row=sample("a",999 if query.startswith("timestamp(probe_success") else 1)
                if not query.startswith("timestamp(probe_success"):
                    row["value"][1]=True
                return io.BytesIO(json.dumps({"status":"success","data":{"resultType":"vector","result":[row]}}).encode())
        output=io.StringIO()
        with patch.object(m,"build_opener",return_value=Opener()), patch.object(m.time,"time",return_value=1000), patch("sys.argv",["readout","windows"]), redirect_stdout(output):
            self.assertEqual(m.main(),2)
        self.assertEqual(json.loads(output.getvalue())["state"],"UNKNOWN")
