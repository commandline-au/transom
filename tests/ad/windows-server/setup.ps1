# Makes this Windows Server a domain controller for corp.test, as a small
# office would have it: AD, DNS and DHCP on one box. Runs at each sign-in
# until done (it restarts twice). Progress goes to the first serial port.
$ErrorActionPreference = 'Stop'
$port = New-Object System.IO.Ports.SerialPort COM1,115200
$port.Open()
function Say($t) { $port.WriteLine("WINDC: $t"); Add-Content C:\setup\log.txt $t }
trap { Say ("ERROR " + $_.Exception.Message + " at " + $_.InvocationInfo.PositionMessage); $port.Close(); exit 1 }
$stage = if (Test-Path C:\setup\stage) { Get-Content C:\setup\stage } else { '0' }
Say "stage $stage"
Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name TestSetup -Value 'powershell -NoProfile -ExecutionPolicy Bypass -File C:\setup\setup.ps1'
switch ($stage) {
  '0' {
    $if = (Get-NetAdapter | Select-Object -First 1).ifIndex
    New-NetIPAddress -InterfaceIndex $if -IPAddress 10.77.0.1 -PrefixLength 24 | Out-Null
    Set-DnsClientServerAddress -InterfaceIndex $if -ServerAddresses 127.0.0.1
    powercfg /change monitor-timeout-ac 0
    Say 'installing roles'
    Install-WindowsFeature AD-Domain-Services, DNS, DHCP -IncludeManagementTools | Out-Null
    Set-Content C:\setup\stage '1'
    $pw = ConvertTo-SecureString 'Admin-pass-1' -AsPlainText -Force
    Say 'making the domain'
    Install-ADDSForest -DomainName corp.test -DomainNetbiosName CORP -InstallDns -SafeModeAdministratorPassword $pw -Force -NoRebootOnCompletion | Out-Null
    $port.Close(); Restart-Computer -Force
  }
  '1' {
    for ($i = 0; $i -lt 120; $i++) { try { Get-ADDomain | Out-Null; Get-ADGroup 'Domain Admins' | Out-Null; break } catch { Start-Sleep 5 } }
    Say 'domain is up'
    # The test people's passwords hold their names, which Windows refuses.
    Set-ADDefaultDomainPasswordPolicy -Identity corp.test -ComplexityEnabled $false -MinPasswordLength 6
    function NewUser($n, $p, $extra) { New-ADUser -Name $n -SamAccountName $n -UserPrincipalName "$n@corp.test" -AccountPassword (ConvertTo-SecureString $p -AsPlainText -Force) -Enabled $true -PasswordNeverExpires $true @extra }
    New-Item C:\shared, C:\inventory -ItemType Directory -Force | Out-Null
    Set-Content C:\shared\hello.txt 'hello from the domain'
    if (-not (Get-SmbShare shared -ErrorAction SilentlyContinue)) { New-SmbShare -Name shared -Path C:\shared -ReadAccess 'CORP\Domain Users' | Out-Null }
    if (-not (Get-SmbShare inventory -ErrorAction SilentlyContinue)) { New-SmbShare -Name inventory -Path C:\inventory -ChangeAccess 'CORP\Domain Computers' | Out-Null }
    icacls C:\inventory /grant 'CORP\Domain Computers:(OI)(CI)M' | Out-Null
    foreach ($n in 'alice', 'bob', 'carol') { try { Remove-ADUser $n -Confirm:$false } catch { } }  # from a run cut short
    NewUser alice 'Alice-pass-1' @{ HomeDirectory = '\\windc.corp.test\shared'; HomeDrive = 'H:' }
    NewUser bob 'Bob-pass-1' @{}
    NewUser carol 'Carol-pass-1' @{}
    New-ADGroup Staff -GroupScope Global
    Add-ADGroupMember Staff alice
    Add-ADGroupMember 'Domain Admins' carol
    Add-DhcpServerInDC -DnsName windc.corp.test -IPAddress 10.77.0.1
    Add-DhcpServerv4Scope -Name office -StartRange 10.77.0.100 -EndRange 10.77.0.200 -SubnetMask 255.255.255.0
    Set-DhcpServerv4OptionValue -DnsServer 10.77.0.1 -DnsDomain corp.test -Force
    Restart-Service dhcpserver
    Set-Content C:\setup\stage '2'
    $o = Get-CimInstance Win32_OperatingSystem
    Say ("version " + $o.Caption + " " + $o.Version)
    Say 'BUILT'
    $port.Close(); Stop-Computer -Force
  }
  default {
    for ($i = 0; $i -lt 120; $i++) { try { Get-ADUser alice | Out-Null; if ((Get-Service netlogon, dns, dhcpserver | ? Status -ne Running).Count -eq 0) { break } } catch { }; Start-Sleep 2 }
    Say 'READY'
    $port.Close()
  }
}
