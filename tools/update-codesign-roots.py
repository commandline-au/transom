#!/usr/bin/env python3
"""Makes Transom's code-signing trust store (docs/security.md, "The trust store"):
the roots Microsoft's Trusted Root Program trusts for Code Signing and for Time
Stamping, from the Common CA Database's report for Microsoft (CDLA-Permissive-2.0,
attribution to the CCADB), plus Microsoft's own product roots 2010 and 2011, which
that report doesn't list, fetched from Microsoft and checked against their known
SHA-256 fingerprints. Roots with the status Included or NotBefore are taken
(NotBefore: Windows stops trusting certificates issued after a date the report
doesn't give, so Transom keeps trusting them; docs/security.md, quirks).

  tools/update-codesign-roots.py [CSV-WITH-PEM-FILE]

Writes recipes/transom-init/files/usr/lib/transom/codesign/{code-signing,time-stamping}.pem.
Run it by hand now and then (each Transom update ships what it made); review the diff."""
import csv, hashlib, io, os, ssl, sys, urllib.request, base64

REPORT = "https://ccadb.my.salesforce-sites.com/microsoft/IncludedCACertificateReportForMSFTCSVPEM"
EXTRA = [
    ("Microsoft Root Certificate Authority 2010", "http://www.microsoft.com/pki/certs/MicRooCerAut_2010-06-23.crt", "DF545BF919A2439C36983B54CDFC903DFA4F37D3996D8D84B4C31EEC6F3C163E"),
    ("Microsoft Root Certificate Authority 2011", "http://www.microsoft.com/pki/certs/MicRooCerAut2011_2011_03_22.crt", "847DF6A78497943F27FC72EB93F9A637320A02B561D0A91B09E87A7807ED7C61"),
]
OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "recipes", "transom-init", "files", "usr", "lib", "transom", "codesign")

def fetch(url):
    req = urllib.request.Request(url, headers={"User-Agent": "transom-build"})
    return urllib.request.urlopen(req, timeout=60, context=ssl.create_default_context()).read()

def pem_der(pem):
    body = "".join(l for l in pem.strip().splitlines() if not l.startswith("-----"))
    return base64.b64decode(body)

def to_pem(der):
    b = base64.b64encode(der).decode()
    return "-----BEGIN CERTIFICATE-----\n" + "\n".join(b[i:i + 64] for i in range(0, len(b), 64)) + "\n-----END CERTIFICATE-----\n"

text = open(sys.argv[1], encoding="utf-8").read() if len(sys.argv) > 1 else fetch(REPORT).decode("utf-8")
rows = list(csv.DictReader(io.StringIO(text)))
stores = {"Code Signing": [], "Time Stamping": []}
for r in rows:
    if r["Microsoft Status"] not in ("Included", "NotBefore"):
        continue
    ekus = [e.strip() for e in r["Microsoft EKUs"].split(";")]
    der = pem_der(r["PEM Info"].strip().strip("'"))
    fp = hashlib.sha256(der).hexdigest().upper()
    if fp != r["SHA-256 Fingerprint"].replace(":", "").upper():
        sys.exit(f"fingerprint mismatch for {r['CA Common Name or Certificate Name']}")
    for k in stores:
        if k in ekus:
            stores[k].append((r["CA Common Name or Certificate Name"], r["CA Owner"], r["Microsoft Status"], fp, der))
for name, url, want in EXTRA:
    der = fetch(url)
    fp = hashlib.sha256(der).hexdigest().upper()
    if fp != want:
        sys.exit(f"{name}: fingerprint {fp}, expected {want}")
    for k in stores:
        stores[k].append((name, "Microsoft Corporation", "Microsoft product root (not in the CCADB report)", fp, der))
os.makedirs(OUT, exist_ok=True)
for k, fname in (("Code Signing", "code-signing.pem"), ("Time Stamping", "time-stamping.pem")):
    certs = sorted(stores[k], key=lambda c: (c[1].lower(), c[0].lower(), c[3]))
    with open(os.path.join(OUT, fname), "w") as f:
        f.write(f"# Transom's trust store for {k} (docs/security.md): {len(certs)} roots.\n")
        f.write("# From the Common CA Database's report of Microsoft's Trusted Root Program\n")
        f.write(f"# ({REPORT}), CDLA-Permissive-2.0,\n")
        f.write("# attribution: Common CA Database (CCADB); plus Microsoft's product roots 2010\n")
        f.write("# and 2011. Made by tools/update-codesign-roots.py; don't edit by hand.\n\n")
        for name, owner, status, fp, der in certs:
            f.write(f"# {name} ({owner}; {status})\n# SHA-256 {fp}\n{to_pem(der)}\n")
    print(f"{fname}: {len(certs)} roots")
