# Tests `allot update` end to end on Windows, in two steps, in a throwaway USERPROFILE. First an
# older real release is installed with install.ps1 and runs allotd with a lease, this tree's build
# is packed as a setup and served as a release on a loopback port, and the allot.exe built from
# this tree updates the install to it; a wrong checksum comes first and must change nothing. Then
# the installed allotd, which has the update routes, is asked about a release one patch version
# higher (a second build of this tree) and starts the update itself: POST /update/check,
# POST /update/start, `allot.exe update` running detached from allotd, the silent setup, allotd's
# restart. The setup also writes the real user's PATH, Apps & features entry and logon task, so
# this is for CI's throwaway runners, not a PC with an Allot install. Run from the workspace root
# after `cargo build --release --locked` and build-next-version.sh, which leaves the two builds
# in target\update\tree and target\update\next, with Inno Setup installed
# (install-inno-setup.ps1); OLD_VERSION names the release to start from.
#   test-update.ps1
$ErrorActionPreference = 'Stop'

$old = if ($env:OLD_VERSION) { $env:OLD_VERSION } else { '0.6.0' }
$root = (Get-Location).Path
$tree = if ($env:TREE_DIR) { $env:TREE_DIR } else { Join-Path $root 'target\update\tree' }
$nextTree = if ($env:NEXT_DIR) { $env:NEXT_DIR } else { Join-Path $root 'target\update\next' }
$allot = Join-Path $tree 'allot.exe'
$work = Join-Path ([IO.Path]::GetTempPath()) "allot-update-$([guid]::NewGuid())"
$userHome = Join-Path $work 'home'
$serverPort = 47933
$daemonPort = 47934
$api = "http://127.0.0.1:$daemonPort"
$installed = Join-Path $userHome '.allot\bin\allot.exe'
$outcomeFile = Join-Path $userHome '.allot\update-install.json'
$failures = 0
$started = @()

function Check([string]$Message) {
    Write-Host "ok: $Message"
}

function Problem([string]$Message) {
    Write-Host "FAIL: $Message"
    $script:failures++
}

function Stop-Started {
    foreach ($process in $script:started) {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
    }
}

# Runs $Exe with $Arguments and waits for it, not for what it starts: allotd and the tray app
# inherit a pipe and would hold it open. The output goes through files.
function Invoke-Program([string]$Exe, [string[]]$Arguments = @(), [int]$TimeoutSecs = 900) {
    $id = [guid]::NewGuid()
    $out = Join-Path $work "$id.out"
    $err = Join-Path $work "$id.err"
    $parameters = @{
        FilePath = $Exe; NoNewWindow = $true; PassThru = $true
        RedirectStandardOutput = $out; RedirectStandardError = $err
    }
    if ($Arguments) { $parameters.ArgumentList = $Arguments }
    $process = Start-Process @parameters
    $null = $process.Handle
    if (-not $process.WaitForExit($TimeoutSecs * 1000)) {
        $process.Kill()
        throw "$Exe was still running after $TimeoutSecs s"
    }
    $output = "$(Get-Content -Raw $out)$(Get-Content -Raw $err)"
    [pscustomobject]@{ Code = $process.ExitCode; Output = $output }
}

function Get-Health { Invoke-RestMethod -Uri "$api/health" }

function Get-Token { (Get-Content -Raw (Join-Path $userHome '.allot\token')).Trim() }

# One call to allotd's token-protected routes; the answer is the status code and the JSON body.
function Invoke-Api([string]$Path, [string]$Method = 'Get') {
    $response = Invoke-WebRequest -Uri "$api$Path" -Method $Method -UseBasicParsing `
        -Headers @{ Authorization = "Bearer $(Get-Token)" } -SkipHttpErrorCheck
    [pscustomobject]@{
        Code = [int]$response.StatusCode
        Body = $response.Content | ConvertFrom-Json
    }
}

function Get-UpdateStatus { (Invoke-Api '/ui/state').Body.update }

# Runs $Condition until it is true, or until $Seconds have passed; an error counts as false.
function Wait-Until([scriptblock]$Condition, [int]$Seconds) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ($true) {
        try {
            if (& $Condition) { return $true }
        } catch {
            $null = $_
        }
        if ((Get-Date) -ge $end) { return $false }
        Start-Sleep -Seconds 1
    }
}

function Get-Outcome {
    if (Test-Path $outcomeFile) { Get-Content -Raw $outcomeFile | ConvertFrom-Json }
}

function Get-OutcomeState { (Get-Outcome).state }

# Packs the three exes of folder $Folder as a setup for $Version in the release folder, with its
# .sha256, and returns the file names.
function New-Release([string]$Folder, [string]$Version) {
    $download = Join-Path $work "release\download\v$Version"
    $payload = Join-Path $work "payload-$Version"
    New-Item -ItemType Directory -Path $download, $payload | Out-Null
    foreach ($exe in 'allot.exe', 'allotd.exe', 'allot-mcp.exe') {
        Copy-Item (Join-Path $Folder $exe) $payload
    }
    & $iscc /Qp "/DAppVersion=$Version" "/DPayload=$payload" "/O$download" `
        (Join-Path $root 'installer\allot.iss') | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "ISCC exited with $LASTEXITCODE" }
    $setup = "allot-$Version-setup.exe"
    $hash = (Get-FileHash (Join-Path $download $setup) -Algorithm SHA256).Hash.ToLower()
    $good = "$hash  $setup"
    $sumFile = Join-Path $download "$setup.sha256"
    Set-Content -Path $sumFile -NoNewline -Value $good
    [pscustomobject]@{ Setup = $setup; SumFile = $sumFile; GoodSum = $good }
}

# Takes a lease held by a process that outlives the update and returns its id. The holder is
# the PowerShell that ran the probe and then sleeps: the probe's second ancestry line is its pid
# and start time, the way the daemon identifies a session's process.
function New-Lease([string]$Label) {
    $report = Join-Path $work "holder-$Label.txt"
    $holder = Start-Process (Join-Path $PSHOME 'pwsh.exe') -PassThru -WindowStyle Hidden `
        -ArgumentList '-NoProfile', '-NonInteractive', '-Command',
            "& '$allot' probe --out '$report'; Start-Sleep 3600"
    $script:started += $holder
    foreach ($attempt in 1..100) {
        if ((Test-Path $report) -and (Get-Item $report).Length -gt 0) { break }
        Start-Sleep -Milliseconds 100
    }
    $lines = Get-Content $report
    $header = 0..($lines.Count - 1) | Where-Object { $lines[$_] -like '-- ancestry*' } |
        Select-Object -First 1
    if ($null -eq $header) { throw "the probe report has no ancestry: $lines" }
    $parent = $lines[$header + 2].Trim() -split '\s+'
    if ([int]$parent[0] -ne $holder.Id) {
        throw "the probe found holder $($parent[0]), not $($holder.Id): $lines"
    }
    # The lease reserves nothing, so no machine load can keep it queued: what this test checks is
    # that a lease outlives the restart, not what it asks for. With no headroom (see the config
    # below) the free cores are never below zero, so a request for zero always fits.
    $body = @{
        holder = @{ session = $Label; pid = [int]$parent[0]; pid_start_time = [uint64]$parent[2] }
        profile = @{
            custom = @{ cores = 0; ram_mb = 0; gpu_pct = 0; vram_mb = 0; est_secs = 30 }
        }
        kind = 'normal'
        label = $Label
        wait_timeout_secs = 10
    } | ConvertTo-Json -Depth 5
    $response = Invoke-RestMethod -Uri "$api/leases" -Method Post -ContentType 'application/json' `
        -Headers @{ Authorization = "Bearer $(Get-Token)" } -Body $body
    if ($response.lease.state -ne 'active') {
        throw "the lease is not active: $($response | ConvertTo-Json -Depth 8 -Compress)"
    }
    $response.lease.id
}

function Test-LeaseActive([int]$Id) {
    $leases = (Invoke-Program $installed @('leases', '--json')).Output | ConvertFrom-Json
    @($leases | Where-Object { $_.id -eq $Id -and $_.state -eq 'active' }).Count -eq 1
}

try {
    New-Item -ItemType Directory -Path $userHome | Out-Null
    foreach ($dir in $tree, $nextTree) {
        foreach ($exe in 'allot.exe', 'allotd.exe', 'allot-mcp.exe') {
            if (-not (Test-Path (Join-Path $dir $exe))) {
                throw "$dir\$exe is missing: run cargo build --release --locked and build-next-version.sh first"
            }
        }
    }
    $version = ((& $allot --version) -split ' ')[1]
    $next = ((& (Join-Path $nextTree 'allot.exe') --version) -split ' ')[1]
    if ($version -eq $old) { throw "this tree is $version, the release to start from" }
    if ($next -eq $version) { throw "the next build is $next, the same as this tree" }

    $iscc = Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 7\ISCC.exe'

    # Every program this script runs works in the throwaway profile. The setup finds its log
    # folder through the shell, which expands %USERPROFILE%, so LOCALAPPDATA moves with it for
    # allot.exe to find the same install.log. ALLOT_CLAUDE points nowhere, so nothing is
    # registered with a real Claude Code.
    $env:USERPROFILE = $userHome
    $env:LOCALAPPDATA = Join-Path $userHome 'AppData\Local'
    $env:ALLOT_CLAUDE = Join-Path $userHome 'no-claude.exe'
    $env:ALLOT_UPDATE_BASE = "http://127.0.0.1:$serverPort/releases"

    Write-Host "--- this tree as release $version, and the next build as $next"
    $release = New-Release $tree $version
    $setup = $release.Setup
    $sumFile = $release.SumFile
    $goodSum = $release.GoodSum

    $serverLog = Join-Path $work 'server.log'
    $server = Start-Process python -PassThru -NoNewWindow `
        -RedirectStandardError $serverLog -RedirectStandardOutput (Join-Path $work 'server.out') `
        -ArgumentList "`"$root\.github\scripts\serve-release.py`"", "`"$work\release`"",
            $serverPort, "v$version"
    $started += $server
    foreach ($attempt in 1..50) {
        try {
            $status = (Invoke-WebRequest -Uri "http://127.0.0.1:$serverPort/releases/latest" `
                -Method Head -UseBasicParsing -MaximumRedirection 0 `
                -SkipHttpErrorCheck).StatusCode
            if ($status -eq 302) { break }
            Start-Sleep -Milliseconds 100
        } catch {
            Start-Sleep -Milliseconds 100
        }
    }

    Write-Host "--- release $old, installed with install.ps1 into a throwaway USERPROFILE"
    $app = Join-Path $userHome '.allot'
    New-Item -ItemType Directory -Path $app | Out-Null
    # A port of its own; a heartbeat timeout longer than this script, since nothing here sends
    # heartbeats; and no headroom. allotd keeps 15% of the cores out of every grant, and a busy
    # runner (right after ISCC packs a setup, the 10 s load average still holds its tail) can use
    # up the other 85% by itself, which leaves nothing for any lease, however small.
    Set-Content -Path (Join-Path $app 'config.toml') -Value @"
[daemon]
port = $daemonPort

[leases]
heartbeat_ttl_secs = 900

[admission]
headroom_pct = 0
"@
    $result = Invoke-Program (Join-Path $PSHOME 'pwsh.exe') @(
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File',
        (Join-Path $root 'install.ps1'), '-Version', $old, '-NoClaude', '-NoLaunchAtLogon')
    Write-Host $result.Output
    if ($result.Code -ne 0) { throw "install.ps1 exited with $($result.Code)" }
    $found = & $installed --version
    if ($found -ne "allot $old") { throw "expected allot $old, got $found" }
    $result = Invoke-Program $installed @('daemon', 'start')
    if ($result.Code -ne 0) { throw "allot daemon start failed: $($result.Output)" }
    $oldHealth = Get-Health
    if ($oldHealth.version -ne $old) { throw "allotd is $($oldHealth.version), not $old" }
    Check "allotd $old runs, pid $($oldHealth.pid)"

    Write-Host '--- a lease, held by a process that outlives the update'
    $lease = New-Lease 'e2e-update'
    Check "lease $lease is active"

    Write-Host '--- a wrong checksum changes nothing'
    Set-Content -Path $sumFile -NoNewline -Value "$('0' * 64)  $setup"
    $result = Invoke-Program $allot @('update')
    if ($result.Code -eq 0) {
        Problem "an update with a wrong checksum succeeded: $($result.Output)"
    } elseif (-not $result.Output.Contains('does not match its checksum')) {
        Problem "a wrong checksum failed for another reason: $($result.Output)"
    } else {
        Check 'a wrong checksum is refused'
    }
    if ((& $installed --version) -eq "allot $old" -and (Get-Health).pid -eq $oldHealth.pid) {
        Check "allot and allotd are still $old"
    } else {
        Problem 'the failed update changed the install'
    }
    if ((Get-OutcomeState) -ne 'failed') { Problem 'the failed update left no failed record' }
    Set-Content -Path $sumFile -NoNewline -Value $goodSum

    Write-Host "--- allot update to $version"
    $result = Invoke-Program $allot @('update')
    Write-Host $result.Output
    if ($result.Code -ne 0) { throw "allot update exited with $($result.Code)" }
    $now = & $installed --version
    if ($now -eq "allot $version") { Check "the install is $now" } else {
        Problem "expected allot $version, got $now"
    }
    $health = Get-Health
    if ($health.version -eq $version -and $health.pid -ne $oldHealth.pid) {
        Check "allotd restarted: $version, pid $($health.pid) after pid $($oldHealth.pid)"
    } else {
        Problem "allotd did not restart on ${version}: $($health | ConvertTo-Json -Compress)"
    }
    if (Test-LeaseActive $lease) {
        Check "lease $lease is still active after the restart"
    } else {
        Problem "lease $lease was not restored"
    }
    if ((Get-OutcomeState) -ne 'succeeded') { Problem 'the update left no succeeded record' }
    if (-not $result.Output.Contains('restarted allotd on the new build')) {
        Problem 'the update did not say it restarted allotd'
    }
    $uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\' +
        '{7C1E4B2A-3D5F-4E8B-9A61-2F0C5D8E4B17}_is1'
    $displayed = (Get-ItemProperty $uninstall).DisplayVersion
    if ($displayed -eq $version) { Check "Apps & features says $displayed" } else {
        Problem "Apps & features says $displayed, not $version"
    }
    if (Test-Path (Join-Path $userHome ".allot\updates\$version")) {
        Problem 'the download folder was left behind'
    }

    Write-Host "--- allotd updates $version to $next through its own routes"
    # The allotd now running is this tree's, so it has the routes; it inherited ALLOT_UPDATE_BASE.
    $null = New-Release $nextTree $next
    Set-Content -Path (Join-Path $work 'release\latest.tag') -Value "v$next"
    $routesLease = New-Lease 'e2e-update-routes'
    Check "lease $routesLease is active"
    $beforePid = (Get-Health).pid

    $answer = Invoke-Api '/update/check' 'Post'
    if ($answer.Code -ne 202) { throw "POST /update/check answered $($answer.Code)" }
    $offered = Wait-Until {
        $update = Get-UpdateStatus
        $update.state -eq 'available' -and $update.latest -eq $next
    } 60
    if (-not $offered) {
        throw "allotd does not offer ${next}: $(Get-UpdateStatus | ConvertTo-Json -Compress)"
    }
    Check "allotd offers $next after POST /update/check"

    $answer = Invoke-Api '/update/start' 'Post'
    if ($answer.Code -ne 202 -or $answer.Body.state -ne 'installing') {
        throw "POST /update/start answered $($answer.Code): $($answer.Body | ConvertTo-Json -Compress)"
    }
    Check 'POST /update/start answered 202 installing'
    $finished = Wait-Until {
        $outcome = Get-Outcome
        $null -ne $outcome -and "$($outcome.version)".TrimStart('v') -eq $next -and
            $outcome.state -in 'succeeded', 'failed'
    } 900
    if (-not $finished) { throw 'the update the route started did not finish within 900 s' }
    if ((Get-OutcomeState) -ne 'succeeded') {
        Problem "the update the route started failed: $(Get-Content -Raw $outcomeFile)"
    }
    if (-not (Wait-Until { (Get-Health).version -eq $next } 120)) {
        Problem "allotd is not ${next}"
    }

    $now = & $installed --version
    if ($now -eq "allot $next") { Check "the install is $now" } else {
        Problem "expected allot $next, got $now"
    }
    $afterPid = (Get-Health).pid
    if ($afterPid -ne $beforePid) {
        Check "allotd restarted: $next, pid $afterPid after pid $beforePid"
    } else {
        Problem "allotd kept pid $beforePid"
    }
    if (Test-LeaseActive $routesLease) {
        Check "lease $routesLease is still active after the restart"
    } else {
        Problem "lease $routesLease was not restored"
    }
    $upToDate = Wait-Until {
        $update = Get-UpdateStatus
        $update.state -eq 'up_to_date' -and $update.installed -eq $next -and $update.latest -eq $next
    } 30
    if ($upToDate) { Check "allotd $next reports up_to_date" } else {
        Problem "allotd $next does not report up_to_date: $(Get-UpdateStatus | ConvertTo-Json -Compress)"
    }
    if (-not (Test-Path $outcomeFile)) { Problem 'the run left no update-install.json' }
    $updateLog = Join-Path $userHome '.allot\logs\update.log'
    if ((Test-Path $updateLog) -and
        (Get-Content -Raw $updateLog).Contains('restarted allotd on the new build')) {
        Check 'logs\update.log holds the run'
    } else {
        Problem 'logs\update.log is missing or does not hold the run'
    }
    $displayed = (Get-ItemProperty $uninstall).DisplayVersion
    if ($displayed -eq $next) { Check "Apps & features says $displayed" } else {
        Problem "Apps & features says $displayed, not $next"
    }
    if (Test-Path (Join-Path $userHome ".allot\updates\$next")) {
        Problem "the download folder of $next was left behind"
    }
} catch {
    Write-Host "error: $_"
    $failures++
} finally {
    Stop-Started
    if ($failures) {
        foreach ($log in @(
            @('the release server log', (Join-Path $work 'server.log')),
            @('the update log allotd wrote', (Join-Path $userHome '.allot\logs\update.log')),
            @('the update record', $outcomeFile)
        )) {
            if (Test-Path $log[1]) {
                Write-Host "--- $($log[0])"
                Get-Content $log[1]
            }
        }
        # Why a lease ended is only here: each transition is logged with its reason.
        $daemonLog = Join-Path $userHome '.allot\logs\allotd.log'
        if (Test-Path $daemonLog) {
            Write-Host '--- the last lines of the allotd log'
            Get-Content $daemonLog -Tail 60
        }
    }
    Remove-Item -Recurse -Force -Path $work -ErrorAction SilentlyContinue
}

if ($failures) {
    Write-Host "$failures check(s) failed"
    exit 1
}
Write-Host 'all checks passed'
