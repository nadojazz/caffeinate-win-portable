# verify-release.ps1 - end-to-end check of the published v1.0.0 release.
# Run with: powershell.exe -NoProfile -ExecutionPolicy Bypass -File verify-release.ps1
$ErrorActionPreference = 'Continue'

$downloads = Join-Path $env:USERPROFILE 'Downloads'
$setupUrl  = 'https://github.com/nadojazz/caffeinate-win-portable/releases/download/v1.0.0/caffeinate-setup.exe'
$zipUrl    = 'https://github.com/nadojazz/caffeinate-win-portable/releases/download/v1.0.0/caffeinate-portable.zip'
$setup     = Join-Path $downloads 'caffeinate-setup.exe'
$zip       = Join-Path $downloads 'caffeinate-portable.zip'
$expected  = @{
  'caffeinate-setup.exe'    = 'CA959FF0DF59B2B50F4DE6B711F6A9596DE77EF2B1259EEA15C53DFBBA015DAD'
  'caffeinate-portable.zip' = '0CC96B87319F8C2A69ECEA3C27BFB1A08155E212132D181596CD40481CCED46E'
}
$results = @()

function Check($name, [bool]$ok, $detail) {
  if ($ok) { Write-Output ("OK   {0,-24} {1}" -f $name, $detail); $script:results += $true }
  else     { Write-Output ("FAIL {0,-24} {1}" -f $name, $detail); $script:results += $false }
}

function Run-Case($name, [string[]]$argv, [double]$min, [double]$max, [int]$code, [string]$needle) {
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $out = (& caffeinate @argv 2>&1 | Out-String)
  $sw.Stop()
  $d = $sw.Elapsed.TotalSeconds
  $ok = ($LASTEXITCODE -eq $code) -and ($d -ge $min) -and ($d -le $max)
  if ($needle) { $ok = $ok -and ($out -match $needle) }
  Check $name $ok ("{0:N2}s exit={1}" -f $d, $LASTEXITCODE)
}

Write-Output '=== STEP 1: download and verify ==='
try {
  Invoke-WebRequest -Uri $setupUrl -OutFile $setup -UseBasicParsing -TimeoutSec 120
  Invoke-WebRequest -Uri $zipUrl   -OutFile $zip   -UseBasicParsing -TimeoutSec 120
  Check 'download' $true 'both assets downloaded'
} catch {
  Check 'download' $false $_.Exception.Message
  exit 1
}
foreach ($f in @($setup, $zip)) {
  $n = Split-Path $f -Leaf
  $h = (Get-FileHash $f -Algorithm SHA256).Hash
  Check ("hash $n") ($h -eq $expected[$n]) $h
}

Write-Output '=== STEP 2: install ==='
$uninst = Join-Path $env:LOCALAPPDATA 'Programs\Caffeinate\unins000.exe'
if (Test-Path $uninst) {
  $p = Start-Process -FilePath $uninst -ArgumentList '/VERYSILENT','/NORESTART' -Wait -PassThru
  Check 'uninstall' ($p.ExitCode -eq 0) "exit=$($p.ExitCode)"
} else {
  Check 'uninstall' $true 'nothing installed yet'
}
$userPath = [Environment]::GetEnvironmentVariable('Path','User')
$entries = @($userPath -split ';' | Where-Object { $_ -match 'Caffeinate' })
Check 'PATH cleaned' ($entries.Count -eq 0) "entries=$($entries.Count)"

$p = Start-Process -FilePath $setup -ArgumentList '/VERYSILENT','/NORESTART','/NOCANCEL','/SUPPRESSMSGBOXES' -Wait -PassThru
Check 'install' ($p.ExitCode -eq 0) "exit=$($p.ExitCode)"
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Caffeinate\caffeinate.exe'
Check 'installed exe' (Test-Path $installed) (Get-Item $installed -ErrorAction SilentlyContinue).Length
$userPath = [Environment]::GetEnvironmentVariable('Path','User')
$entries = @($userPath -split ';' | Where-Object { $_ -match 'Caffeinate' })
Check 'user PATH' ($entries.Count -eq 1) ($entries -join ',')

Write-Output '=== STEP 3: command resolution and help ==='
$env:PATH = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + $userPath
$w = (& where.exe caffeinate 2>&1 | Out-String)
Check 'where.exe' ($w -match 'Caffeinate') $w.Trim()
$h = (& caffeinate -h 2>&1 | Out-String)
Check 'English help' (($h -match 'usage: caffeinate.exe') -and ($h -notmatch '[^\x00-\x7F]')) $h.Trim()
$e = (& caffeinate -z 2>&1 | Out-String)
Check 'English error' ($e -match 'unknown option: -z') $e.Trim()

Write-Output '=== STEP 4: timed scenarios ==='
Run-Case 'idle -t 2'          @('-d','-t','2')                              1.7 3.2   0 ''
Run-Case 'all flags -t 2'     @('-mdisu','-t','2')                          1.7 3.2   0 'no Windows equivalent'
Run-Case 'user active -t 2'   @('-u','-i','-t','2')                         1.7 3.2   0 ''
Run-Case 'quick command'      @('-i','cmd','/c','exit','0')                 0.0 1.0   0 ''
Run-Case 'last of 2 and 5'    @('-t','2','cmd','/c','ping','-n','6','127.0.0.1') 4.3 7.5 0 ''
Run-Case 'last of 7 and 3'    @('-t','7','cmd','/c','ping','-n','4','127.0.0.1') 6.3 10.0 0 ''
Run-Case 'bad PID'            @('-i','-w','999999')                         0.0 1.0   1 ''
$proc = Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-Command','Start-Sleep 3' -PassThru -WindowStyle Hidden
Run-Case 'wait for PID'       @('-i','-w',"$($proc.Id)")                    2.3 5.0   0 ''

$pass = @($results | Where-Object { $_ }).Count
$fail = @($results | Where-Object { -not $_ }).Count
Write-Output "=== SUMMARY pass=$pass fail=$fail ==="
if ($fail -gt 0) { exit 1 }
exit 0
