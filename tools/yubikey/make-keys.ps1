# The window that makes a YubiKey's release keys (docs/updates.md, Making
# the keys). tools/yubikey-make opens it. With Yubico's ykman, for one
# YubiKey at a time: checks its firmware and that its keys' slots are empty,
# has the PIN, PUK and management key changed (typed here, into ykman, and
# nowhere else), makes the Secure Boot key (slot 9c, RSA 2048) and the update
# key (slot 9a, Ed25519) on it, and leaves their public halves and Yubico's
# attestations (proof they were made on a real YubiKey) in the folder.
param(
  [Parameter(Mandatory = $true)][ValidateSet('release', 'spare')][string]$Name,
  [Parameter(Mandatory = $true)][string]$Folder
)
# Not 'Stop': Windows PowerShell turns ykman's stderr into errors; its exit
# codes are checked instead.
$ErrorActionPreference = 'Continue'
function Say([string]$text, [string]$colour = 'Gray') { Write-Host $text -ForegroundColor $colour }
function Stop-Here([string]$why) { Say ''; Say $why 'Red'; Say ''; Read-Host 'Press Enter to close this window' | Out-Null; exit 1 }
function Ask([string]$question) { (Read-Host "$question (y/n)") -match '^[yY]' }

$Host.UI.RawUI.WindowTitle = "Transom: making the $Name YubiKey's keys"
Say "Making the $Name YubiKey's keys" 'Cyan'
Say ''

# ykman: on the PATH, or where Yubico's installer puts it.
$ykman = (Get-Command ykman.exe -ErrorAction SilentlyContinue).Source
if (-not $ykman) {
  foreach ($d in @("$env:ProgramFiles\Yubico\YubiKey Manager CLI", "$env:ProgramFiles\Yubico\YubiKey Manager")) {
    if (Test-Path -LiteralPath "$d\ykman.exe") { $ykman = "$d\ykman.exe"; break }
  }
}
if (-not $ykman) { Stop-Here "Yubico's ykman isn't installed. Install the YubiKey Manager CLI (the .msi without -qt in its name), then run this again." }
Say "ykman: $ykman ($((& $ykman --version) -join ' '))" 'DarkGray'

# One YubiKey at a time, so the keys go on the one meant.
while ($true) {
  $list = @(& $ykman list 2>$null | Where-Object { $_ })
  if ($list.Count -eq 1) { break }
  if ($list.Count -eq 0) { Say "Put the $Name YubiKey in a USB port." 'Yellow' } else { Say "There are $($list.Count) YubiKeys in: take out all but the $Name one." 'Yellow' }
  Read-Host 'Press Enter when it is' | Out-Null
}
$info = & $ykman info
$serial = ($info | Select-String -Pattern 'Serial number:\s*(\d+)').Matches.Groups[1].Value
$fw = ($info | Select-String -Pattern 'Firmware version:\s*([\d.]+)').Matches.Groups[1].Value
Say "YubiKey: $($list[0])"
Say "Serial number $serial, firmware $fw"
if (-not $fw -or ([version]$fw -lt [version]'5.7.4')) { Stop-Here "This YubiKey's firmware is ${fw}: Transom's keys need 5.7.4 or later (Ed25519). YubiKey firmware can't be updated, so this one can't hold them." }

# Its keys' slots must be empty: nothing already on it is replaced.
# (keys info answers only for a slot with a key: firmware 5.3 and later.)
# The one exception: a run that stopped after the Secure Boot key, whose
# public half it kept in its temporary folder, goes on with the update key.
$tmp = Join-Path $env:TEMP "transom-yubikey-$serial"
$used = @('9a', '9c') | Where-Object { & $ykman piv keys info $_ *> $null; $LASTEXITCODE -eq 0 }
$resume = $false
if ($used -and ($used -join ',') -eq '9c' -and (Test-Path -LiteralPath "$tmp\secureboot.pem")) {
  $onKey = (& $ykman piv keys export 9c - 2>$null) -join "`n"
  $kept = (Get-Content -LiteralPath "$tmp\secureboot.pem") -join "`n"
  $resume = $onKey.Trim() -and ($onKey.Trim() -eq $kept.Trim())
}
if ($used -and -not $resume) { Stop-Here "This YubiKey already has a key in slot 9a or 9c. Nothing was changed. (A key made by mistake is cleared with: ykman piv reset, which erases all its PIV keys.)" }
Say ''
if ($resume) {
  Say 'Its PIN, PUK and management key were changed, and its Secure Boot key made, last time: only its update key is left to make.' 'Yellow'
  if (-not (Ask "Make the $Name update key on YubiKey $serial")) { Stop-Here 'Nothing was changed.' }
} elseif (-not (Ask "Make the $Name keys on YubiKey $serial")) { Stop-Here 'Nothing was changed.' }

if (-not $resume) {
Say ''
Say '1. The PIN (6 to 8 characters). A new YubiKey''s PIN is 123456.' 'Cyan'
Say '   You will type it at every release, so choose one you can remember; write it somewhere safe.'
& $ykman piv access change-pin
if ($LASTEXITCODE) { Stop-Here 'The PIN wasn''t changed. Run this again.' }
Say ''
Say '2. The PUK (6 to 8 characters), which unblocks a PIN typed wrongly three times. A new YubiKey''s PUK is 12345678.' 'Cyan'
Say '   Keep it apart from the PIN; it is rarely needed.'
& $ykman piv access change-puk
if ($LASTEXITCODE) { Stop-Here 'The PUK wasn''t changed. Run this again: the PIN is already changed, so the slots check passes.' }
Say ''
Say '3. The management key: a new random one, kept on the YubiKey behind the PIN.' 'Cyan'
Say '   When asked for the current management key, just press Enter (a new YubiKey has the default one); then type the PIN.'
& $ykman piv access change-management-key --generate --protect
if ($LASTEXITCODE) { Stop-Here 'The management key wasn''t changed. Run this again.' }
}

Say ''
Say '4. The keys. Type the PIN when asked; the YubiKey may blink: touch it if it does.' 'Cyan'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
if (-not $resume) {
  & $ykman piv keys generate -a RSA2048 --pin-policy ONCE --touch-policy CACHED 9c "$tmp\secureboot.pem"
  if ($LASTEXITCODE) { Stop-Here 'The Secure Boot key wasn''t made. Run this again.' }
}
& $ykman piv keys generate -a ED25519 --pin-policy ONCE --touch-policy CACHED 9a "$tmp\update.pem"
if ($LASTEXITCODE) { Stop-Here 'The update key wasn''t made (a PIN typed wrongly?). Run this again: it goes on from here.' }
# Yubico's attestations: each key's certificate, signed by the YubiKey's
# own attestation key, whose certificate (slot f9) Yubico signed.
& $ykman piv keys attest 9c "$tmp\attest-9c.pem"
& $ykman piv keys attest 9a "$tmp\attest-9a.pem"
& $ykman piv certificates export f9 "$tmp\attest-f9.pem"
Set-Content -LiteralPath "$tmp\yubikey.txt" -Value @("name = $Name", "serial = $serial", "firmware = $fw", "made = $((Get-Date).ToString('yyyy-MM-dd HH:mm'))") -Encoding ascii

# Only the public halves and certificates go across: nothing secret.
$to = Join-Path $Folder "$Name-$serial"
New-Item -ItemType Directory -Force -Path $to | Out-Null
Copy-Item -Path "$tmp\*" -Destination $to -Force
Remove-Item -Recurse -Force -LiteralPath $tmp
Say ''
Say "Done: the $Name keys are on YubiKey $serial." 'Green'
Say "Their public halves are in $to."
Say 'Take this YubiKey out, write its name on it (release or spare), and tell Claude it is done.'
Say ''
Read-Host 'Press Enter to close this window' | Out-Null
