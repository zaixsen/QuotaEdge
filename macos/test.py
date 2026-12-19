"""Exercise the packaged application without account or network access."""
import os
import subprocess
import pathlib
import tempfile

with tempfile.TemporaryDirectory() as d:
    fixture = pathlib.Path(d) / "codex"
    fixture.write_text("""#!/usr/bin/env python3
import json,sys,time
for line in sys.stdin:
    request=json.loads(line)
    if request["method"]=="initialize":
        print(json.dumps({"id":1,"result":{}}),flush=True)
    elif request["method"]=="account/rateLimits/read":
        data={"rateLimits":{"primary":{"windowDurationMins":300,"usedPercent":9},
              "secondary":{"windowDurationMins":10080,"usedPercent":32,"resetsAt":int(time.time())+6000}},
              "rateLimitResetCredits":{"availableCount":1}}
        print(json.dumps({"id":2,"result":data}),flush=True)
        break
    else:
        assert request["method"]=="initialized"
""")
    fixture.chmod(0o700)
    result = subprocess.run(["dist/Quota Edge.app/Contents/MacOS/QuotaEdge", "--smoke-test"],
        env=dict(os.environ, QUOTA_EDGE_CODEX=str(fixture)), timeout=50, check=True,
        stdout=subprocess.PIPE, text=True)
    print(result.stdout)
    assert "smoke test passed" in result.stdout
