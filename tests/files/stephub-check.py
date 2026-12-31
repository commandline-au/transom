"""tests/vm/role-stephub.ini: StepHub on Transom, from the test host through a forwarded port. Makes the first
administrator, allows PROC PYTHON and AI tokens for programmers, then runs a program (a data set in a server library
and a PROC PYTHON step in bubblewrap's sandbox) through StepHub's MCP endpoint, plain HTTP only.
Prints STEPHUB-OK when everything worked, else what didn't.
   python3 stephub-check.py HOST PORT"""
import json, sys, http.cookiejar, urllib.request, urllib.error
BASE = f"http://{sys.argv[1]}:{sys.argv[2]}"
jar = http.cookiejar.CookieJar(); op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
def call(method, path, body=None, headers=None):
    r = urllib.request.Request(BASE + path, data=json.dumps(body).encode() if body is not None else None, method=method,
                               headers={**({"Content-Type": "application/json"} if body is not None else {}), **(headers or {})})
    try:
        with op.open(r, timeout=300) as x: return x.status, json.loads(x.read() or b"null")
    except urllib.error.HTTPError as e: return e.code, json.loads(e.read() or b"null")
bad = []
def need(c, what):
    print(("ok   " if c else "FAIL ") + what, flush=True)
    if not c: bad.append(what)
st, _ = call("POST", "/api/auth/setup", {"name": "admin", "fullName": "Test Admin", "password": "correct-horse-1"})
need(st == 200, "the first administrator is made in the browser's way")
st, _ = call("POST", "/api/auth/signin", {"name": "admin", "password": "correct-horse-1"})
need(st == 200, "she signs in")
st, l = call("GET", "/api/admin/licence")
need(st == 200 and l["state"] == "evaluation", "without a licence it is an evaluation")
call("POST", "/api/admin/libraries", {"name": "shop"})
call("POST", "/api/admin/libraries/shop", {"grants": [{"grantee": "role:programmer", "access": "write"}]})
st, _ = call("POST", "/api/admin/permissions", {"python": ["programmer"], "mcp": ["programmer"], "pythonNetwork": False, "pythonMaxSeconds": 120})
need(st == 200, "PROC PYTHON and AI tokens allowed for programmers")
st, t = call("POST", "/api/me/tokens", {"name": "transom test", "days": 1})
need(st == 200 and t["token"].startswith("sth_"), "an AI token is made")
code = """data shop.sales; do i = 1 to 50; amount = i * 2; output; end; run;
proc python; submit;
import os
df = STEP.sd2df('shop.sales')
print('PYSUM', int(df['amount'].sum()))
print('PYETC', os.path.exists('/etc/shadow'))
endsubmit; run;"""
st, r = call("POST", "/mcp", {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "run_step", "arguments": {"code": code}}},
             {"Authorization": "Bearer " + t["token"], "Accept": "application/json, text/event-stream"})
text = "".join(c.get("text", "") for c in (r or {}).get("result", {}).get("content", []))
need("SHOP.SALES has 50 observations" in text, "a program writes a server library")
need("PYSUM 2550" in text, "PROC PYTHON reads it (pandas, in bubblewrap's sandbox)")
need("PYETC False" in text, "and Python can't see the system's files")
# SQL Server's driver refuses to start without ICU; with it, it gets as far as finding no server there
st, r = call("POST", "/api/admin/connections/test", {"engine": "SQLSVR", "server": "127.0.0.1", "port": "9", "database": "none", "user": "none", "password": "none"})
need(st == 200 and not r["ok"] and "ICU" not in r["message"] and "nvariant" not in r["message"], "SQL Server's driver works here (it looks for a server): " + str((r or {}).get("message"))[:200])
if bad: print(text[-2500:])
print("STEPHUB-OK" if not bad else "STEPHUB-FAILED: " + "; ".join(bad)); sys.exit(1 if bad else 0)
