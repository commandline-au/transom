"""Load for the soak run (tools/soak.sh): keeps StepHub busy from the test host until a deadline.
Signs in as the administrator stephub-check.py made, makes an AI token, then loops: programs (a data step and
PROC MEANS, PROC SQL, now and then PROC PYTHON) through the MCP endpoint, library, table and server reads, and new
browser sessions signing in and out. Errors are counted, not fatal: StepHub is restarted during the soak.
Prints a LOAD line every 5 minutes and LOAD-DONE at the end.
   python3 stephub-load.py HOST PORT SECONDS"""
import json, sys, time, http.cookiejar, urllib.request, urllib.error
BASE = f"http://{sys.argv[1]}:{sys.argv[2]}"
END = time.time() + float(sys.argv[3])

def opener():
    return urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

def call(op, method, path, body=None, headers=None):
    r = urllib.request.Request(BASE + path, data=json.dumps(body).encode() if body is not None else None, method=method,
                               headers={**({"Content-Type": "application/json"} if body is not None else {}), **(headers or {})})
    try:
        with op.open(r, timeout=300) as x:
            return x.status, json.loads(x.read() or b"null")
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read() or b"null")
        except ValueError:
            return e.code, None
    except (OSError, ValueError):
        return 0, None

def signed_in():
    op = opener()
    st, _ = call(op, "POST", "/api/auth/signin", {"name": "admin", "password": "correct-horse-1"})
    return op if st == 200 else None

def token():
    while time.time() < END:
        op = signed_in()
        if op:
            st, t = call(op, "POST", "/api/me/tokens", {"name": "soak", "days": 7})
            if st == 200:
                return t["token"]
        time.sleep(5)
    return None

PROGRAMS = [
    """data shop.sales; do i = 1 to 2000; amount = mod(i * 7, 113); region = mod(i, 5); output; end; run;
proc means data=shop.sales noprint; class region; var amount; output out=work.m sum=total; run;""",
    """proc sql; create table work.top as select region, sum(amount) as total from shop.sales group by region order by total desc; quit;""",
    """proc python; submit;
df = STEP.sd2df('shop.sales')
print('PYSUM', int(df['amount'].sum()))
endsubmit; run;""",
]

ok = err = 0
counts = {}
tok = token()
last = time.time()
i = 0
while tok and time.time() < END:
    i += 1
    kind = "python" if i % 10 == 0 else ("sql" if i % 3 == 0 else ("session" if i % 7 == 0 else "data"))
    if kind == "session":
        op = signed_in()
        good = bool(op) and all(call(op, "GET", u)[0] == 200 for u in ("/api/server", "/api/admin/libraries", "/api/v/tables"))
        if op:
            call(op, "POST", "/api/auth/signout", {})
    else:
        code = PROGRAMS[{"data": 0, "sql": 1, "python": 2}[kind]]
        st, r = call(urllib.request.build_opener(), "POST", "/mcp",
                     {"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": "run_step", "arguments": {"code": code}}},
                     {"Authorization": "Bearer " + tok, "Accept": "application/json, text/event-stream"})
        res = (r or {}).get("result") or {}
        good = st == 200 and bool(res.get("content")) and not res.get("isError")
        if st == 401:
            tok = token() or tok
    ok += good
    err += not good
    counts[kind] = counts.get(kind, 0) + 1
    if time.time() - last >= 300:
        last = time.time()
        print(f"LOAD t={int(END - time.time())}s-left ok={ok} err={err} {counts}", flush=True)
    time.sleep(0.5)
print(f"LOAD-DONE ok={ok} err={err} {counts}", flush=True)
sys.exit(0 if tok and ok > 0 and err <= max(20, ok // 50) else 1)
