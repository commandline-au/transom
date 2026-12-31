#!/usr/bin/env python3
"""Mozilla's root certificate list (NSS certdata.txt) as a PEM bundle of the
certificates trusted to identify websites, for gnutls and Wine.

usage: certdata2bundle.py certdata.txt nssckbi.h > ca-certificates.crt
"""

import base64
import re
import sys


def objects(path):
    """Each object in certdata.txt as {attribute: value}."""
    obj, key, octets = {}, None, None
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if octets is not None:
            if line == "END":
                obj[key] = bytes(octets)
                octets = None
            else:
                octets.extend(int(o, 8) for o in line.split("\\")[1:])
            continue
        if not line or line.startswith("#"):
            continue
        parts = line.split(" ", 2)
        if parts[0] == "CKA_CLASS" and obj:
            yield obj
            obj = {}
        if len(parts) >= 2 and parts[1] == "MULTILINE_OCTAL":
            key, octets = parts[0], bytearray()
        elif len(parts) == 3:
            obj[parts[0]] = parts[2].strip('"') if parts[1] == "UTF8" else parts[2]
        elif len(parts) == 2 and parts[0] == "BEGINDATA":
            pass
    if obj:
        yield obj


def main():
    certs, trusted = [], set()
    for o in objects(sys.argv[1]):
        ident = (o.get("CKA_ISSUER"), o.get("CKA_SERIAL_NUMBER"))
        if o.get("CKA_CLASS") == "CKO_CERTIFICATE":
            certs.append((ident, o["CKA_LABEL"], o["CKA_VALUE"]))
        elif o.get("CKA_CLASS") == "CKO_NSS_TRUST" and o.get("CKA_TRUST_SERVER_AUTH") == "CKT_NSS_TRUSTED_DELEGATOR":
            trusted.add(ident)
    version = ""
    for line in open(sys.argv[2], encoding="utf-8"):
        m = re.match(r'#define NSS_BUILTINS_LIBRARY_VERSION "(.*)"', line)
        if m:
            version = m.group(1)
    out = sys.stdout
    out.write("# Certificate authorities trusted to identify websites, from Mozilla's\n")
    out.write(f"# root list (NSS certdata.txt, builtins version {version}). Written by\n")
    out.write("# Transom's ca-certificates recipe; changes here are lost.\n")
    n = 0
    for ident, label, der in certs:
        if ident not in trusted:
            continue
        b64 = base64.b64encode(der).decode()
        out.write(f"\n# {label}\n-----BEGIN CERTIFICATE-----\n")
        out.write("\n".join(b64[i:i + 64] for i in range(0, len(b64), 64)))
        out.write("\n-----END CERTIFICATE-----\n")
        n += 1
    if n < 50:
        sys.exit(f"only {n} trusted certificates found; certdata.txt not understood")
    print(f"{n} certificates", file=sys.stderr)


main()
