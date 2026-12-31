# The window that signs a release with a YubiKey (docs/updates.md, Signing
# keys). tools/yubikey-sign opens it. It asks for the key's PIN once, then
# signs what tbuild leaves in the folder, saying what each thing is, until it
# is closed. The PIN goes to the YubiKey and nowhere else.
param(
  [Parameter(Mandatory = $true)][string]$Folder,
  # The tests' pretend YubiKey, its PINs, and how many requests to answer.
  $TestCard, [string[]]$TestPins, [int]$TestCount
)
$ErrorActionPreference = 'Stop'
if (-not ('Transom.Piv' -as [type])) { Add-Type -TypeDefinition (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'piv.cs')) -ReferencedAssemblies System.Core, System.Numerics }
$script:pins = [System.Collections.Queue]@($TestPins | Where-Object { $_ })
$script:piv = $null

function Say([string]$text, [string]$colour = 'Gray') { Write-Host $text -ForegroundColor $colour }

# Only plain characters reach the window, whatever a request says.
function Plain([string]$text) { $t = $text -replace '[^\x20-\x7e]', '?'; if ($t.Length -gt 200) { $t.Substring(0, 200) + '...' } else { $t } }

function Read-Pin {
  if ($TestCard) {
    if ($script:pins.Count -eq 0) { throw [Transom.SignException]'the test has no more PINs' }
    return , [Text.Encoding]::ASCII.GetBytes($script:pins.Dequeue())
  }
  $s = Read-Host 'PIN of this YubiKey (nothing shows as you type)' -AsSecureString
  $p = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($s)
  try {
    $b = New-Object byte[] $s.Length
    for ($i = 0; $i -lt $s.Length; $i++) { $b[$i] = [Runtime.InteropServices.Marshal]::ReadInt16($p, 2 * $i) -band 0xff }
    return , $b
  } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($p); $s.Dispose() }
}

function Close-Key { if ($script:piv) { $script:piv.Dispose(); $script:piv = $null } }

function Open-Key {
  Close-Key
  $told = ''
  while (-not $script:piv) {
    $why = ''
    try {
      if ($TestCard) { $script:piv = New-Object Transom.Piv $TestCard; break }
      $r = [Transom.WinCard]::Readers()
      if ($r.Count -eq 1) { $script:piv = New-Object Transom.Piv (New-Object Transom.WinCard $r[0]) }
      elseif ($r.Count -gt 1) { $why = 'More than one YubiKey is plugged in: leave only the one to sign with.' }
      else { $why = 'Plug in the YubiKey.' }
    } catch { $why = "The YubiKey can't be used: $(Get-Why $_)." }
    if ($why -and $why -ne $told) { Say $why Yellow; $told = $why }
    if (-not $script:piv) { Start-Sleep -Milliseconds 500 }
  }
  Say "YubiKey $($script:piv.Serial), firmware $($script:piv.Version)."
}

function Get-Why($e) { $x = $e.Exception; while ($x.InnerException) { $x = $x.InnerException }; $x.Message.TrimEnd('.') }

function Unlock-Key {
  while (-not $script:piv.Unlocked()) {
    $left = $script:piv.TriesLeft()
    if ($left -eq 0) { throw [Transom.SignException]'the PIN is blocked (too many wrong ones): unblock it with the PUK in Yubico Authenticator' }
    if ($left -gt 0 -and $left -lt 3) { Say "Careful: $left more wrong PIN$(if ($left -ne 1) { 's' }) before this YubiKey blocks it." Yellow }
    $pin = Read-Pin
    try {
      $r = $script:piv.Verify($pin)
      if ($r -eq 0) { Say 'The PIN is right. It lasts until this window closes or the key comes out.' Green }
      else { Say 'That PIN is wrong.' Red }
    } catch [Transom.SignException] { Say "$(Get-Why $_)." Red
    } finally { [Array]::Clear($pin, 0, $pin.Length) }
  }
}

function Sign-Request([hashtable]$q, [byte[]]$data) {
  if ($q.kind -notin 'rsa2048', 'ed25519' -or $q.slot -notmatch '^9[acde]$') { throw [Transom.SignException]'the request makes no sense' }
  $slot = [Convert]::ToByte($q.slot, 16)
  $touches = 0
  while ($true) {
    if (-not $script:piv) { Open-Key }
    try {
      $k = $script:piv.Info($slot)
      if (-not $k -or $k.Public -ne $q.public) {
        if ($TestCard) { throw [Transom.SignException]"this YubiKey doesn't hold $($q.name)" }
        Say "This YubiKey doesn't hold $($q.name). Take it out and plug in the one that does." Yellow
        $old = $script:piv.Serial
        Close-Key
        while ([Transom.WinCard]::Readers().Count -gt 0) { Start-Sleep -Milliseconds 300 }
        continue
      }
      if ($k.Kind -ne $q.kind) { throw [Transom.SignException]"that key is $($k.Kind), not $($q.kind)" }
      Unlock-Key
      if ($k.TouchPolicy -gt 1) { Say '  Touch the YubiKey if it is blinking.' Cyan }
      $sig = $script:piv.Sign($slot, $q.kind, $data)
      if ($sig) { return , $sig }
      # Refused: the PIN's session ended (asked for again), or no touch in time.
      if ($script:piv.Unlocked()) {
        $touches++
        if ($touches -ge 20) { throw [Transom.SignException]"the YubiKey wasn't touched" }
        Say '  Not touched in time: trying again.' Yellow
      }
    } catch {
      $why = Get-Why $_
      if ($why -notmatch 'taken out|reset by another') { throw }
      Say "Waiting: $why." Yellow
      Close-Key
    }
  }
}

function Write-Answer([string]$base, [string]$ext, [byte[]]$bytes) {
  [IO.File]::WriteAllBytes("$base.answer", $bytes)
  [IO.File]::Move("$base.answer", "$base.$ext")
}

if (-not $TestCard) { $Host.UI.RawUI.WindowTitle = 'Transom: signing with the YubiKey' }
Say 'Signing Transom with the YubiKey. Leave this window open while a release builds,' White
Say 'and close it afterwards. Sign only when you are building a release yourself.' White
$done = 0
try {
  Open-Key
  Unlock-Key
  Say 'Waiting for something to sign.'
  while (-not $TestCount -or $done -lt $TestCount) {
    foreach ($req in @(Get-ChildItem -LiteralPath $Folder -Filter *.req | Sort-Object LastWriteTime)) {
      $base = $req.FullName.Substring(0, $req.FullName.Length - 4)
      if ((Test-Path -LiteralPath "$base.sig") -or (Test-Path -LiteralPath "$base.no")) { continue }
      try {
        $q = @{}
        foreach ($l in [IO.File]::ReadAllLines($req.FullName)) { if ($l -match '^(\w+) = (.*)$') { $q[$Matches[1]] = $Matches[2].Trim() } }
        $q.what = Plain $q.what; $q.name = Plain $q.name
        $data = [IO.File]::ReadAllBytes("$base.data")
      } catch [IO.IOException] { continue }
      Say "$(Get-Date -Format HH:mm:ss)  $($q.what), with $($q.name)" White
      # An update says for itself what it is.
      if ($q.kind -eq 'ed25519') { [Text.Encoding]::ASCII.GetString($data) -split "`n" | Where-Object { $_ -match '^(name|version|serial) = ' } | Select-Object -First 3 | ForEach-Object { Say "    $(Plain $_)" } }
      try {
        Write-Answer $base 'sig' (Sign-Request $q $data)
        Say '  Signed.' Green
      } catch {
        $why = Get-Why $_
        Say "  Not signed: $why." Red
        try { Write-Answer $base 'no' ([Text.Encoding]::UTF8.GetBytes($why)) } catch { }
      }
      $done++
    }
    Start-Sleep -Milliseconds 200
  }
} finally { Close-Key }
