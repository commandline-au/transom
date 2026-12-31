#!/usr/bin/env python3
"""contacts.py: every address a network recording contacts (docs/testing.md, "What Transom contacts").

  tools/contacts.py FILE.pcap                    names looked up, connections (with the TLS or HTTP name),
                                                 and what is said on the local network
  tools/contacts.py FILE.pcap --only NAME ...    fails if anything else on the internet was looked up or
                                                 connected to (a NAME stands for what is below it too)

A VM is recorded with QEMU's filter-dump (tests/vm/jalousie-quiet.ini). No packages needed."""
import struct,sys,collections,time,ipaddress
f=open(sys.argv[1],'rb'); g=f.read(24); e='<' if g[:4] in(b'\xd4\xc3\xb2\xa1',b'\x4d\x3c\xb2\xa1') else '>'
dns=collections.OrderedDict(); ip2name={}; flows=collections.OrderedDict(); lan=collections.OrderedDict(); t0=None
def name(b,o):
    out=[];j=0;end=None
    while True:
        l=b[o]
        if l==0: o+=1; break
        if l>=192:
            if end is None: end=o+2
            o=((l&63)<<8)|b[o+1]; j+=1
            if j>20: break
            continue
        out.append(b[o+1:o+1+l].decode('latin1')); o+=1+l
    return '.'.join(out),(end or o)
def parsedns(p):
    i,fl,qd,an=struct.unpack('>HHHH',p[:8]); o=12; qs=[]
    for _ in range(qd): n,o=name(p,o); ty=struct.unpack('>H',p[o:o+2])[0]; o+=4; qs.append((n,ty))
    ans=[]
    for _ in range(an):
        n,o=name(p,o); ty,cl,tt,ln=struct.unpack('>HHIH',p[o:o+10]); o+=10
        if ty in(1,28): ans.append(str(ipaddress.ip_address(p[o:o+ln])))
        o+=ln
    return fl>>15,qs,ans
def sni(d):
    try:
        if d[0]!=22 or d[5]!=1: return None
        o=43; o+=1+d[o]; o+=2+struct.unpack('>H',d[o:o+2])[0]; o+=1+d[o]; end=o+2+struct.unpack('>H',d[o:o+2])[0]; o+=2
        while o+4<=end:
            t,l=struct.unpack('>HH',d[o:o+4]); o+=4
            if t==0: return d[o+5:o+l].decode('latin1')
            o+=l
    except Exception: return None
def rec(t): return time.strftime('%H:%M:%S',time.localtime(t))
last=0
while True:
    h=f.read(16)
    if len(h)<16: break
    s,u,n,_=struct.unpack(e+'IIII',h); b=f.read(n); t=s; t0=t0 or t; last=t
    et=struct.unpack('>H',b[12:14])[0]
    if et==0x800: ihl=(b[14]&15)*4; pr=b[23]; src=str(ipaddress.ip_address(b[26:30])); dst=str(ipaddress.ip_address(b[30:34])); l4=b[14+ihl:14+struct.unpack('>H',b[16:18])[0]]
    elif et==0x86dd: pr=b[20]; src=str(ipaddress.ip_address(b[22:38])); dst=str(ipaddress.ip_address(b[38:54])); l4=b[54:]
    else: lan.setdefault('ethertype %04x'%et,[0,t])[0]+=1; continue
    if pr not in(6,17): lan.setdefault(f'ip protocol {pr} to {dst}',[0,t])[0]+=1; continue
    sp,dp=struct.unpack('>HH',l4[:4]); pl=l4[8:] if pr==17 else l4[(l4[12]>>4)*4:]
    if pr==17 and 53 in(sp,dp) and len(pl)>12:
        try: r,qs,ans=parsedns(pl)
        except Exception: continue
        for q,ty in qs:
            if not r: d=dns.setdefault(q,[0,t,t]); d[0]+=1; d[2]=t
            else:
                for x in ans: ip2name.setdefault(x,q)
        continue
    peer=(dst,dp) if not(src==dst) and (src.startswith('10.0.2.15') or src.startswith('fec0') or src.startswith('fe80')) else (src,sp)
    a=ipaddress.ip_address(dst)
    if a.is_multicast or dst.endswith('.255') or dst=='255.255.255.255': 
        x=''
        if dp in(5353,5355) and len(pl)>12:
            try: x=' '+', '.join(sorted({q for q,_ in parsedns(pl)[1]}))
            except Exception: pass
        lan.setdefault(f'{dst}:{dp}{x}',[0,t])[0]+=1; continue
    fl=flows.setdefault((pr,)+peer,dict(first=t,last=t,up=0,down=0,sni=set(),syn=0)); fl['last']=t
    fl['up' if peer==(dst,dp) else 'down']+=len(pl)
    if pr==6 and peer==(dst,dp):
        if l4[13]&0x12==2: fl['syn']+=1
        x=sni(pl)
        if x: fl['sni'].add(x)
        if dp==80 and pl[:4] in(b'GET ',b'POST',b'HEAD'): fl['sni'].add('http '+pl.split(b'\r\n')[0].decode('latin1')[:120])
# An encrypted hello shows its host's name in place of the site's (Cloudflare's
# is always this one): the name looked up for the address says which site.
for (p,a,d),v in flows.items():
    if 'cloudflare-ech.com' in v['sni'] and ip2name.get(a): v['sni'].discard('cloudflare-ech.com'); v['sni'].add(ip2name[a])
if '--only' in sys.argv:
    ok=sys.argv[sys.argv.index('--only')+1:]
    fine=lambda n: any(n.lower()==o or n.lower().endswith('.'+o) for o in ok)
    local=lambda a: not ipaddress.ip_address(a).is_global
    bad={f'looked up {q}' for q in dns if not fine(q)}
    for (p,a,d),v in flows.items():
        if not local(a):
            names=v['sni'] or {ip2name.get(a,'')}
            if not all(n and fine(n) for n in names): bad.add(f"connected to {a} port {d} {' '.join(x[:80] for x in sorted(names)[:3])}")
    if t0 is None: sys.exit('nothing was recorded')
    print('\n'.join(sorted(bad)) or 'nothing else contacted')
    sys.exit(1 if bad else 0)
print(f'recorded {rec(t0)} to {rec(last)} ({(last-t0)/3600:.1f} h)')
print('\nNames looked up (times, first, last)')
for q,(c,a,z) in dns.items(): print(f'  {c:5} {rec(a)} {rec(z)}  {q}')
print('\nConnections (proto address port, connections, sent, received, first, last, name)')
for (p,a,d),v in flows.items(): print(f"  {'tcp' if p==6 else 'udp'} {a} {d}  x{v['syn']} up {v['up']} down {v['down']}  {rec(v['first'])}-{rec(v['last'])}  {', '.join(sorted(v['sni'])) or ip2name.get(a,'')}")
print('\nOn the local network')
for k,(c,a) in lan.items(): print(f'  {c:5} {rec(a)} {k}')
