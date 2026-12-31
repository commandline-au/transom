#!/usr/bin/env python3
"""Fetches a WS-Discovery responder's metadata as Windows' Network view
would (tests/vm/role-files.ini): a WS-Transfer Get to TCP HOST:HTTPPORT for
the computer's uuid, which the test's probe inside the VM printed on the
serial line as "WSD-UUID=<uuid>". Prints the pub:Computer line
("NAME/Workgroup:WORKGROUP") and exits 0, or exits 1.
Usage: wsd-probe.py HOST HTTPPORT SERIAL-LOG

The UDP probe itself is sent from inside the VM, not from here: when
transom-wsd says Hello it sends multicast from port 3702, and QEMU's user
networking then makes an outgoing flow for the guest's port 3702 that
shadows the port forward to it, so probes forwarded from the host stopped
arriving once the service had joined the group (role-files failed that way,
and passed only while the join failed). Real networks have no such layer."""
import re, sys, urllib.request, uuid

host, http_port, serial = sys.argv[1], int(sys.argv[2]), sys.argv[3]
NS = ('xmlns:soap="http://www.w3.org/2003/05/soap-envelope" '
      'xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"')

found = re.findall(r'WSD-UUID=([0-9a-f-]{36})', open(serial, errors='replace').read())
if not found:
    print('NO-PROBE-MATCH (no WSD-UUID on the serial line)')
    sys.exit(1)
addr = found[-1]
print('PROBE-MATCH', addr)
get = (f'<?xml version="1.0" encoding="utf-8"?><soap:Envelope {NS}><soap:Header>'
       f'<wsa:To>urn:uuid:{addr}</wsa:To>'
       f'<wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action>'
       f'<wsa:MessageID>urn:uuid:{uuid.uuid4()}</wsa:MessageID></soap:Header>'
       f'<soap:Body></soap:Body></soap:Envelope>').encode()
req = urllib.request.Request(f'http://{host}:{http_port}/{addr}', data=get,
                             headers={'Content-Type': 'application/soap+xml'})
body = urllib.request.urlopen(req, timeout=5).read().decode()
m = re.search(r'<pub:Computer>([^<]+)</pub:Computer>', body)
if not m:
    print('NO-METADATA')
    sys.exit(1)
print('COMPUTER', m.group(1))
