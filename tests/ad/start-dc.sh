#!/usr/bin/env bash
# A Samba AD domain controller for the domain tests (tests/vm/domain-*.ini),
# in the test's own container: the domain corp.test (CORP), with test users:
#   alice   Alice-pass-1   in Staff (mapped to standard by the tests)
#   bob     Bob-pass-1     in no mapped group (limited)
#   carol   Carol-pass-1   in Domain Admins (administrator)
# and a share \\<dc>.corp.test\shared holding hello.txt, readable by domain
# users, which is alice's AD home folder (H:), and \\<dc>\inventory, which
# domain computers may write (managed mode's inventory reports).
# The VM reaches the DC's DNS as 10.0.2.2 (QEMU's user network, through
# the container's resolver, set to the DC below) and the DC itself at the container's address,
# which the DNS records name. Prints DC-READY when it answers.
# Run in the background from a test: run setsid bash /src/tests/ad/start-dc.sh > ${out}/dc.log 2>&1 < /dev/null &
# A second run with "restart" starts the same domain again (after the test
# stopped it, for offline sign-in). Windows ACLs are kept in the user.NTACL
# attribute: a container may not write security.* attributes.
set -euo pipefail
D=/tmp/ad-dc
conf=$D/etc/smb.conf
if [ "${1:-}" != restart ]; then
    rm -rf "$D"
    mkdir -p "$D/shared"
    ip=$(getent ahostsv4 "$(cat /etc/hostname)" | awk 'NR==1{print $1}')
    samba-tool domain provision --realm=CORP.TEST --domain=CORP --server-role=dc --dns-backend=SAMBA_INTERNAL \
        --adminpass='Admin-pass-1' --host-ip="$ip" --targetdir="$D" \
        --option="bind interfaces only = no" --option="dns forwarder = none" --option="ldap server require strong auth = no" \
        --option="acl_xattr:security_acl_name = user.NTACL" > "$D/provision.log"
    printf '[shared]\n\tpath = %s/shared\n\tread only = yes\n' "$D" >> "$conf"
    # Computers write their inventory reports here (managed mode).
    printf '[inventory]\n\tpath = %s/inventory\n\tread only = no\n' "$D" >> "$conf"
    mkdir -p "$D/inventory" && chmod 1777 "$D/inventory"
    echo "hello from the domain" > "$D/shared/hello.txt"
    chmod -R a+rX "$D/shared"
fi
samba -s "$conf" -D
# The VM's DNS questions to 10.0.2.2 are answered by QEMU's user network
# (libslirp) from the container's resolver since the snapshot of
# 2026-12-09, not passed to the container's port 53: the container's
# resolver is the DC, so they reach it (the test container's own file).
echo "nameserver 127.0.0.1" > /etc/resolv.conf
for i in $(seq 60); do
    if samba-tool user list -s "$conf" -H "ldap://127.0.0.1" -U Administrator%Admin-pass-1 >/dev/null 2>&1; then break; fi
    sleep 1
done
if [ "${1:-}" != restart ]; then
    st() { samba-tool "$@" -s "$conf"; }
    st domain passwordsettings set --complexity=off --min-pwd-length=6 >/dev/null
    host=$(cat /etc/hostname)
    st user create alice 'Alice-pass-1' --home-directory="\\\\$host.corp.test\\shared" --home-drive=H: >/dev/null
    st user create bob 'Bob-pass-1' >/dev/null
    st user create carol 'Carol-pass-1' >/dev/null
    st group add Staff >/dev/null
    st group addmembers Staff alice >/dev/null
    st group addmembers "Domain Admins" carol >/dev/null
fi
echo DC-READY
