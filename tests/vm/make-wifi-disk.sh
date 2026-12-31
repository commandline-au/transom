#!/usr/bin/env bash
# Builds out/test-wifi.img for the Wi-Fi tests (tests/vm/wifi-*.ini,
# settings-wifi.ini): a data disk with hostapd (the transom-wifitests build
# package) and its settings for two access points on simulated radios
# (mac80211_hwsim): TransomHidden, a hidden WPA2-Personal network on wlan1,
# and TransomCorp, a WPA2-Enterprise network on wlan2 with hostapd's own EAP
# server (PEAP with MSCHAPv2 inside, TTLS with PAP or MSCHAPv2 inside; the
# account robin). Its certificates are made here, fresh, by a test CA
# that nothing trusts. The disk's settings run hostapd as a service
# (test-aps, started by the tests) and keep iwd off those two radios
# (iwd -I), so it uses only wlan0.
# Called by make-test-images.sh; on its own:
#   tools/tb exec bash /src/tests/vm/make-wifi-disk.sh
set -euo pipefail
T=/work/tmp/test-wifi
rm -rf "$T"
mkdir -p "$T/tests/wifi" "$T/config" /work/out
tar --zstd -xf /work/pkgs/transom-wifitests/transom-wifitests-dev-*.tar.zst -C "$T" ./usr/lib/transom/test/hostapd
install -m755 "$T/usr/lib/transom/test/hostapd" "$T/tests/hostapd"
rm -rf "$T/usr"
W="$T/tests/wifi"

# A test CA and the RADIUS server's certificate (radius.transom.test).
openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=Transom test CA" \
    -keyout "$W/ca.key" -out "$W/ca.pem" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -subj "/CN=radius.transom.test" \
    -keyout "$W/server.key" -out "$W/server.csr" 2>/dev/null
printf 'subjectAltName=DNS:radius.transom.test\nextendedKeyUsage=serverAuth\n' > "$W/server.ext"
openssl x509 -req -in "$W/server.csr" -CA "$W/ca.pem" -CAkey "$W/ca.key" -CAcreateserial \
    -days 3650 -extfile "$W/server.ext" -out "$W/server.pem" 2>/dev/null
rm -f "$W/server.csr" "$W/server.ext" "$W/ca.key" "$W/ca.srl"

cat > "$W/hidden.conf" <<'EOF'
interface=wlan1
driver=nl80211
ctrl_interface=/run/hostapd
ssid=TransomHidden
ignore_broadcast_ssid=1
hw_mode=g
channel=1
wpa=2
wpa_key_mgmt=WPA-PSK
rsn_pairwise=CCMP
wpa_passphrase=hidden-pass-123
EOF
cat > "$W/corp.conf" <<'EOF'
interface=wlan2
driver=nl80211
ctrl_interface=/run/hostapd
ssid=TransomCorp
hw_mode=g
channel=6
ieee8021x=1
eapol_version=2
wpa=2
wpa_key_mgmt=WPA-EAP
rsn_pairwise=CCMP
eap_server=1
eap_user_file=/data/tests/wifi/eap_user
ca_cert=/data/tests/wifi/ca.pem
server_cert=/data/tests/wifi/server.pem
private_key=/data/tests/wifi/server.key
logger_stdout=-1
logger_stdout_level=1
EOF
printf '"robin"\tPEAP,TTLS\n"robin"\tMSCHAPV2,TTLS-PAP,TTLS-MSCHAPV2\t"corp-pass-123"\t[2]\n' > "$W/eap_user"
chmod 600 "$W/server.key"

cat > "$T/config/system.ini" <<'EOF'
; Wi-Fi tests (tests/vm/make-wifi-disk.sh): iwd leaves the access points'
; radios alone.
[services.wifi]
exec = /usr/bin/bash -c '/usr/bin/modprobe -q cfg80211; exec /usr/lib/iwd/iwd -I wlan1,wlan2'

[services.test-aps]
description = Test access points on simulated radios (tests/vm/make-wifi-disk.sh)
exec = /usr/bin/bash -c 'modprobe mac80211_hwsim radios=3 && sleep 2 && exec /data/tests/hostapd /data/tests/wifi/hidden.conf /data/tests/wifi/corp.conf'
EOF
# While working on the desktop: DEV=path puts a hand-built transom-desktop in
# /data/dev (bind-mounted over the installed one by hand).
if [ -n "${DEV:-}" ]; then mkdir -p "$T/dev" && install -m755 "$DEV" "$T/dev/transom-desktop"; fi
if [ -n "${DEV_AUTHD:-}" ]; then mkdir -p "$T/dev" && install -m755 "$DEV_AUTHD" "$T/dev/transom-authd"; fi
rm -f /work/out/test-wifi.img
mke2fs -q -t ext4 -L TRANSOM-DATA -E root_owner=0:0 -d "$T" /work/out/test-wifi.img "$( [ -n "${DEV:-}" ] && echo 256M || echo 64M )"
rm -rf "$T"
echo "test-wifi.img made"
