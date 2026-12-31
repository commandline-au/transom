# Runs tools/yubikey/sign.ps1 with a pretend YubiKey (fake-yubikey.cs), which
# gets a wrong PIN first, isn't touched in time once, and forgets its PIN
# once. Started by tools/yubikey-test.
param([string]$Folder, [int]$Count)
$ErrorActionPreference = 'Stop'
$tools = Join-Path $PSScriptRoot '..\..\tools\yubikey'
# One source (C# wants every "using" first).
$both = @((Join-Path $tools 'piv.cs'), (Join-Path $PSScriptRoot 'fake-yubikey.cs')) | ForEach-Object { Get-Content -Raw -LiteralPath $_ }
$using = [regex]::Matches(($both -join "`n"), '(?m)^using [\w.]+;') | ForEach-Object { $_.Value } | Sort-Object -Unique
Add-Type -TypeDefinition (($using -join "`n") + "`n" + (($both -join "`n") -replace '(?m)^using [\w.]+;', '')) -ReferencedAssemblies System.Core, System.Numerics
$card = New-Object Transom.FakeCard
$card.MissTouches = 1
$card.ForgetPinAfter = 2

function Save-Pem([string]$name, [byte[]]$der) {
  [IO.File]::WriteAllText((Join-Path $Folder $name), "-----BEGIN PUBLIC KEY-----`n" + ([Convert]::ToBase64String($der, 'InsertLineBreaks') -replace "`r", '') + "`n-----END PUBLIC KEY-----`n")
}
$n = [Transom.Piv]::Tlv(0x30, [byte[]]([Transom.Piv]::Tlv(2, [byte[]](@(0) + $card.Modulus)) + @(2, 3, 1, 0, 1)))
Save-Pem 'rsa.pem' ([Transom.Piv]::Tlv(0x30, [byte[]](@(0x30, 0x0d, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 1, 1, 5, 0) + [Transom.Piv]::Tlv(3, [byte[]](@(0) + $n)))))
Save-Pem 'ed.pem' ([byte[]](@(0x30, 0x2a, 0x30, 5, 6, 3, 0x2b, 0x65, 0x70, 3, 0x21, 0) + $card.EdPublic))
[IO.File]::WriteAllText((Join-Path $Folder 'ready'), '')
& (Join-Path $tools 'sign.ps1') -Folder $Folder -TestCard $card -TestPins '000000', $card.Pin, $card.Pin -TestCount $Count
"RESULT pins=$($card.Pins) signed=$($card.Signed) closed=$($card.Closed)"
