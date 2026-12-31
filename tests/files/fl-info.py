#!/usr/bin/env python3
"""Asks a Freelancer remake server for its details, as the game's server
list does (tests/vm/role-freelancer.ini): a LiteNetLib unconnected message
(packet type 9) carrying the info magic 0xF1A1F0A1, to UDP HOST:PORT. The
reply is the same kind of message with the info reply (1) and the game data
version (FL-1); its strings are packed (StringSquash), so only those are
checked. Prints SERVER-INFO and exits 0, or exits 1.
Usage: fl-info.py HOST PORT"""
import socket, struct, sys

host, port = sys.argv[1], int(sys.argv[2])
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.settimeout(2)
for _ in range(30):
    s.sendto(bytes([9]) + struct.pack('<I', 0xF1A1F0A1), (host, port))
    try:
        data = s.recv(65536)
    except socket.timeout:
        continue
    if len(data) > 20 and data[0] == 9 and data[1] == 1 and b'FL-1' in data:
        print('SERVER-INFO', len(data), 'bytes')
        sys.exit(0)
    print('ODD-REPLY', data[:40])
    sys.exit(1)
print('NO-REPLY')
sys.exit(1)
