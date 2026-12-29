# RMA: add this Windows computer to your Cloud as a machine.
#
#   $env:RMA_CODE='<code>'; irm https://rma.sh/install.ps1 | iex
#
# The code comes from RMA > Machines > Add a machine. It works once, for an
# hour. This installs RMA for your user, joins it to your Cloud and keeps it
# running with Task Scheduler. RMA only connects out: it never listens on the
# network. Run it again, without a code, to update RMA.
#
# On Windows Server it starts with the computer, which takes an administrator
# once. On other Windows it starts when you sign in.
#
# Environment:
#   RMA_CODE              the code
#   RMA_UNINSTALL         1 to stop and remove RMA (keeps chats),
#                         purge to delete its chats and keys too
#   RMA_START             boot or login, in place of the choice above
#   OPENREMOTE_VERSION    a release tag (default: the latest)
#   OPENREMOTE_BINARY     install this program instead of downloading one
#   OPENREMOTE_RELEASES   where releases are (default: GitHub)
#   OPENREMOTE_CLOUD_API, OPENREMOTE_AUTH_ISSUER
#                         another backend
#
# How it ends, in $LASTEXITCODE: 0 done, 10 RMA does not run on this system,
# 11 an administrator is needed once, 12 installed but not running, 13 could
# not join, 1 anything else. The app reads these when it installs over SSH.

function Install-RmaMachine {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $overSsh = $env:RMA_SETUP -eq 'ssh'
    $code = "$env:RMA_CODE".Trim()
    # Nothing that starts from here on needs to know it.
    Remove-Item Env:RMA_CODE -ErrorAction SilentlyContinue

    function Stop-Rma([int]$ends, [string]$why) {
        $problem = New-Object System.Exception $why
        $problem.Data['ends'] = $ends
        throw $problem
    }

    $root = Join-Path $env:LOCALAPPDATA 'RMA Machine'
    $program = Join-Path $root 'bin\openremote-daemon.exe'
    $data = Join-Path $root 'data'
    $kept = Join-Path $root 'keep.json'
    $portFile = Join-Path $data 'mcp-port'
    $task = "RMA Machine ($env:USERNAME)"
    $asset = 'openremote-daemon-windows-x64.exe'

    # Runs the program with this machine's data, and gives its words. Its exit
    # code is in $LASTEXITCODE.
    function Invoke-Rma([string]$with, [string]$folder, [string[]]$words) {
        $before = $env:OPENREMOTE_DATA_DIR
        $env:OPENREMOTE_DATA_DIR = $folder
        # What a program says on stderr is no error of this script.
        $ErrorActionPreference = 'Continue'
        try { & $with @words 2>$null } finally { $env:OPENREMOTE_DATA_DIR = $before }
    }
    function Get-RmaDevice([string]$folder) {
        Invoke-Rma $program $folder @('status') |
            ForEach-Object { if ($_ -match '^Device: (\S+)') { $Matches[1] } } | Select-Object -First 1
    }
    function Get-RmaRelease {
        if (-not (Test-Path -LiteralPath $program)) { return $null }
        if (Test-Path -LiteralPath $kept) {
            $current = (Get-Content -LiteralPath $kept -Raw | ConvertFrom-Json).current
            if ($current) { return $current }
        }
        "$(Invoke-Rma $program $data @('--version'))" -replace '^openremote-daemon ', ''
    }

    # The addresses this machine was installed with. A later run that does not
    # name them must not take it to another Cloud, or tell another one it left.
    $starter = Join-Path $root 'bin\keep.cmd'
    if (Test-Path -LiteralPath $starter) {
        foreach ($line in [IO.File]::ReadAllLines($starter)) {
            if ($line -notmatch '^set "(OPENREMOTE_CLOUD_API|OPENREMOTE_AUTH_ISSUER|OPENREMOTE_RELEASES)=(.+)"$') { continue }
            $name, $value = $Matches[1], $Matches[2]
            if ([Environment]::GetEnvironmentVariable($name)) { continue }
            Set-Item -Path "Env:$name" -Value $value
            $script:rmaKnown += $name
        }
    }

    # Over SSH, Windows hides its tasks from a user who is no administrator.
    # That is not the same as having none.
    function Get-RmaTask {
        try { Get-ScheduledTask -TaskName $task -ErrorAction Stop } catch {
            if ($_.CategoryInfo.Category -ne 'ObjectNotFound') {
                Stop-Rma 11 'Run the command there once, in a PowerShell opened as administrator'
            }
        }
    }
    function Test-RmaTask { [bool](Get-RmaTask) }

    # Ends the task and every program of this install. Another RMA on this
    # computer, such as the app, runs from a folder of its own and stays.
    function Stop-RmaTask {
        if (Test-RmaTask) { Stop-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue }
        $inside = $root.TrimEnd('\') + '\'
        foreach ($round in 1..40) {
            $running = @(Get-Process -Name 'openremote-daemon' -ErrorAction SilentlyContinue |
                Where-Object { $_.Path -and $_.Path.StartsWith($inside, [StringComparison]::OrdinalIgnoreCase) })
            if ($running.Count -eq 0) { return }
            # They were asked to stop, and had time to.
            if ($round -gt 10) { $running | Stop-Process -Force -ErrorAction SilentlyContinue }
            Start-Sleep -Milliseconds 500
        }
        Stop-Rma 1 'RMA could not be stopped. Restart this computer, then run this again'
    }

    # Windows can hold a program's file for a moment after it ended, for a virus
    # scan for one.
    function Wait-RmaFile([scriptblock]$change) {
        foreach ($round in 1..40) {
            try { & $change; return } catch {
                if ($round -eq 40) { throw }
                Start-Sleep -Milliseconds 500
            }
        }
    }

    function Uninstall-Rma([bool]$purge) {
        if (-not (Test-Path -LiteralPath $root)) { Stop-Rma 1 'RMA is not installed here' }
        if (Test-RmaTask) {
            try { Disable-ScheduledTask -TaskName $task | Out-Null } catch {
                Stop-Rma 11 'Run this in a PowerShell opened as administrator, which is how RMA was installed here'
            }
        }
        Stop-RmaTask
        if (Test-RmaTask) { Unregister-ScheduledTask -TaskName $task -Confirm:$false }
        $left = $true
        if (Test-Path -LiteralPath $program) {
            Invoke-Rma $program $data @('unenroll') | Out-Null
            $left = $LASTEXITCODE -eq 0
        }
        $parts = @('bin', 'versions', 'log', 'keep.json', 'next.json', 'keep.lock', 'online', 'state-before.json')
        if ($purge) { $parts += 'data' }
        foreach ($part in $parts) {
            $path = Join-Path $root $part
            if (Test-Path -LiteralPath $path) { Wait-RmaFile { Remove-Item -LiteralPath $path -Recurse -Force -Confirm:$false } }
        }
        if ($purge) {
            Write-Output 'RMA is removed, with its chats and keys.'
        } else {
            Write-Output "RMA is removed. Its chats are kept in $data."
        }
        if (-not $left) { Write-Output 'It could not be taken off your account from here. Remove it in RMA > Machines.' }
    }

    # ---- what it runs on ----

    if (-not [Environment]::Is64BitOperatingSystem) { Stop-Rma 10 'RMA needs a 64-bit Windows' }
    # From the registry, which every user may read, over SSH too.
    $system = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    # Windows 10 1809 and Server 2019 are the first with what RMA needs.
    if ([int]$system.CurrentBuildNumber -lt 17763) { Stop-Rma 10 "RMA needs Windows 10 1809 or Windows Server 2019, and this is $($system.ProductName)" }
    # Client on a PC, Server or Server Core on a server.
    $server = $system.InstallationType -ne 'Client'
    $me = [Security.Principal.WindowsIdentity]::GetCurrent()
    if ($me.IsSystem) { Stop-Rma 1 'Run this as the user that chats should run as' }
    $administrator = (New-Object Security.Principal.WindowsPrincipal $me).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

    if ($env:RMA_UNINSTALL) { Uninstall-Rma ($env:RMA_UNINSTALL -eq 'purge'); return }
    if ($code -and $code -notmatch '^[A-Za-z0-9_-]+$') { Stop-Rma 13 'That does not look like a code from RMA' }

    # ---- when it starts ----

    $known = Get-RmaTask
    $atBoot = $server
    if ($known) { $atBoot = [bool]($known.Triggers | Where-Object { $_.CimClass.CimClassName -eq 'MSFT_TaskBootTrigger' }) }
    if ($env:RMA_START) { $atBoot = $env:RMA_START -eq 'boot' }
    if (-not $administrator -and $atBoot -and -not $known) {
        # Only an administrator may have something start with the computer.
        Stop-Rma 11 'Run the command there once, in a PowerShell opened as administrator'
    }

    # ---- the program ----

    New-Item -ItemType Directory -Force -Path (Split-Path $program) | Out-Null
    $new = Join-Path $root "install-$([Guid]::NewGuid().ToString('N')).exe"
    try {
        $changed = $false
        if ($env:OPENREMOTE_BINARY) {
            Copy-Item -LiteralPath $env:OPENREMOTE_BINARY -Destination $new
            $changed = $true
        } else {
            $releases = if ($env:OPENREMOTE_RELEASES) { $env:OPENREMOTE_RELEASES } else { 'https://github.com/morewebs/RMA/releases' }
            $tag = $env:OPENREMOTE_VERSION
            if (-not $tag) {
                # Resolved once, so that the program and its checksum come from
                # the same release.
                $ask = [Net.WebRequest]::Create("$releases/latest")
                $ask.Method = 'HEAD'
                $answer = $ask.GetResponse()
                $tag = $answer.ResponseUri.AbsolutePath.TrimEnd('/').Split('/')[-1]
                $answer.Close()
            }
            $release = $tag -replace '^v', ''
            if ((Get-RmaRelease) -eq $release) {
                Write-Output "RMA $release is already here."
            } else {
                Write-Output "Downloading RMA $release"
                Invoke-WebRequest -UseBasicParsing "$releases/download/$tag/$asset" -OutFile $new
                $sums = "$new.sums"
                try {
                    Invoke-WebRequest -UseBasicParsing "$releases/download/$tag/SHA256SUMS-cli-windows-x64" -OutFile $sums
                    $want = Get-Content -LiteralPath $sums | ForEach-Object {
                        $hash, $name = $_ -split '\s+', 2
                        if ("$name".TrimStart('*').Trim() -eq $asset) { $hash }
                    } | Select-Object -First 1
                } finally { Remove-Item -LiteralPath $sums -Force -ErrorAction SilentlyContinue }
                if (-not $want) { Stop-Rma 1 "That release does not list $asset" }
                if ((Get-FileHash -LiteralPath $new -Algorithm SHA256).Hash -ne $want) {
                    Stop-Rma 1 'The download does not match its checksum, so it was not installed'
                }
                $changed = $true
            }
        }
        if ($changed) {
            Invoke-Rma $new $data @('--version') | Out-Null
            if ($LASTEXITCODE -ne 0) { Stop-Rma 10 'RMA does not run on this system' }
            # The installed program wins over what updates left: that is what
            # running this again is for. Nothing may run from there meanwhile.
            Stop-RmaTask
            Wait-RmaFile { Move-Item -LiteralPath $new -Destination $program -Force }
            foreach ($part in 'versions', 'keep.json', 'next.json') {
                $path = Join-Path $root $part
                if (Test-Path -LiteralPath $path) { Wait-RmaFile { Remove-Item -LiteralPath $path -Recurse -Force -Confirm:$false } }
            }
        }
    } finally {
        if (Test-Path -LiteralPath $new) { Remove-Item -LiteralPath $new -Force -Confirm:$false }
    }

    # ---- joining ----

    $joined = 'now'
    $app = Join-Path $env:USERPROFILE '.openremote'
    # A computer whose RMA app is signed in is a machine already. Joining it a
    # second time would show it twice.
    if (-not (Test-Path -LiteralPath $data) -and (Test-Path -LiteralPath $app)) {
        $device = Get-RmaDevice $app
        if ($device) {
            Wait-RmaFile { Remove-Item -LiteralPath $program -Force -Confirm:$false }
            if ($overSsh) {
                Write-Output 'RMA_JOINED=before'
                Write-Output "RMA_DEVICE=$device"
            } else {
                Write-Output 'This computer is a machine already, through its RMA app.'
                Write-Output 'To keep it available with the app closed, open Machines there and press Keep it available.'
            }
            return
        }
    }
    New-Item -ItemType Directory -Force -Path $data | Out-Null
    Invoke-Rma $program $data @('status') | Out-Null
    if ($LASTEXITCODE -eq 0) {
        $joined = 'before'
        if ($code) { Write-Output 'This computer has joined before, so the code was not used.' }
    } else {
        if (-not $code) { Stop-Rma 13 'This computer is not in your Cloud yet. Get a command from RMA > Machines > Add a machine' }
        Invoke-Rma $program $data @('enroll', $code) | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Rma 13 'Could not join. A code works once, for an hour' }
    }
    $device = Get-RmaDevice $data

    # ---- keeping it running ----

    # A task has no environment of its own, so the program is started by a
    # small script that sets it. That script also has no window.
    $lines = @('@echo off', "set `"OPENREMOTE_DATA_DIR=$data`"")
    foreach ($name in 'OPENREMOTE_CLOUD_API', 'OPENREMOTE_AUTH_ISSUER', 'OPENREMOTE_RELEASES') {
        $value = [Environment]::GetEnvironmentVariable($name)
        if (-not $value) { continue }
        if ($value -notmatch '^[A-Za-z0-9:/._-]+$') { Stop-Rma 1 "$name is not a plain address" }
        $lines += "set `"$name=$value`""
    }
    # Its folder must not count as in use, or RMA could not be removed. The task
    # never hears how the program ended, so what crashed starts again from here.
    $lines += @(
        'cd /d "%SystemRoot%"',
        ':start',
        "`"$program`" keep$(if ($atBoot) { ' --boot' })",
        'if "%errorlevel%"=="0" exit /b 0',
        'ping -n 61 127.0.0.1 >nul',
        "if exist `"$program`" goto start"
    )
    # cmd reads a file in the console's code page, so a path outside ASCII
    # needs UTF-8 said first.
    $lines = @($lines[0], 'chcp 65001 >nul') + $lines[1..($lines.Count - 1)]
    $text = ($lines -join "`r`n") + "`r`n"
    $same = (Test-Path -LiteralPath $starter) -and ([IO.File]::ReadAllText($starter) -eq $text)
    if ($changed -or -not $same -or -not $known -or $known.State -ne 'Running') {
        Stop-RmaTask
        [IO.File]::WriteAllText($starter, $text, (New-Object Text.UTF8Encoding $false))
        if (Test-Path -LiteralPath $portFile) { Remove-Item -LiteralPath $portFile -Force -Confirm:$false }

        # conhost takes the quotes off a path with spaces, so the script is
        # started from its own folder.
        $action = New-ScheduledTaskAction -Execute (Join-Path $env:SystemRoot 'System32\conhost.exe') `
            -Argument "--headless `"$env:SystemRoot\System32\cmd.exe`" /d /c .\keep.cmd" `
            -WorkingDirectory (Join-Path $root 'bin')
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -StartWhenAvailable -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero) `
            -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)
        if ($atBoot) {
            $trigger = New-ScheduledTaskTrigger -AtStartup
            # Runs with nobody signed in, and without a stored password.
            $as = New-ScheduledTaskPrincipal -UserId $me.Name -LogonType S4U -RunLevel Limited
        } else {
            $trigger = New-ScheduledTaskTrigger -AtLogOn -User $me.Name
            $as = New-ScheduledTaskPrincipal -UserId $me.Name -LogonType Interactive -RunLevel Limited
        }
        try {
            Register-ScheduledTask -TaskName $task -Action $action -Trigger $trigger -Settings $settings `
                -Principal $as -Description 'Keeps this computer available in RMA' -Force | Out-Null
        } catch {
            Stop-Rma 11 'Run the command there once, in a PowerShell opened as administrator'
        }
        Start-ScheduledTask -TaskName $task
    }

    # Done is only said once RMA itself answers.
    $answered = $false
    foreach ($round in 1..40) {
        $port = if (Test-Path -LiteralPath $portFile) { "$(Get-Content -LiteralPath $portFile -Raw)".Trim() }
        if ($port -match '^\d+$') {
            try {
                Invoke-WebRequest -UseBasicParsing "http://127.0.0.1:$port/healthz" -TimeoutSec 2 | Out-Null
                $answered = $true
                break
            } catch { }
        }
        Start-Sleep -Seconds 1
    }
    if (-not $answered) {
        if (-not $atBoot -and $overSsh) {
            Stop-Rma 12 "RMA is installed, and starts when $env:USERNAME signs in to Windows there. Nobody is signed in now"
        }
        Stop-Rma 12 "RMA is installed, but it did not start. Its log is in $root\log"
    }

    if ($overSsh) {
        Write-Output "RMA_JOINED=$joined"
        Write-Output "RMA_DEVICE=$device"
        return
    }
    Write-Output ''
    Write-Output "RMA $(Get-RmaRelease) is running. This computer is a machine in your Cloud."
    if ($atBoot) {
        Write-Output 'It starts with the computer. Git sign-ins saved in Windows and network drives do not work that way.'
    } else {
        Write-Output 'It starts when you sign in to Windows.'
    }
    Write-Output "  log:       $root\log"
    Write-Output "  uninstall: `$env:RMA_UNINSTALL='1'; irm https://rma.sh/install.ps1 | iex"
}

# Pasted into a window, this must not close it; over SSH, the exit code is the
# answer.
$rmaEnds = 0
$script:rmaKnown = @()
try { Install-RmaMachine } catch {
    $rmaEnds = 1
    if ($_.Exception.Data -and $_.Exception.Data.Contains('ends')) { $rmaEnds = [int]$_.Exception.Data['ends'] }
    [Console]::Error.WriteLine("rma: $($_.Exception.Message)")
}
Remove-Item Env:RMA_UNINSTALL -ErrorAction SilentlyContinue
foreach ($name in $script:rmaKnown) { Remove-Item "Env:$name" -ErrorAction SilentlyContinue }
$global:LASTEXITCODE = $rmaEnds
if ($env:RMA_SETUP -eq 'ssh') { exit $rmaEnds }
