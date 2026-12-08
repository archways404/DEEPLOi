[CmdletBinding()]
param(
    [switch]$SkipRestart
)

$ErrorActionPreference = 'Stop'
$labRoot = $PSScriptRoot
$repoRoot = (Resolve-Path (Join-Path $labRoot '..\..')).Path
$envFile = Join-Path $labRoot '.lab.env'
$composeFile = Join-Path $labRoot 'compose.yaml'
$frontendRoot = Join-Path $repoRoot 'frontend'
$fixtureTags = 1..4 | ForEach-Object { "registry:5000/deplj/context-fixture:1.0.0-r$_" }
$contextName = 'deplj-lab-remote'
$username = 'acceptance-owner'
$password = 'acceptance-only correct horse battery staple'
$runtimeSecret = "deplj-acceptance-runtime-$([Guid]::NewGuid().ToString('N'))"

if (-not (Test-Path -LiteralPath $envFile)) {
    throw "Start the disposable lab first. No environment file exists at $envFile."
}
if (-not (Test-Path -LiteralPath (Join-Path $frontendRoot 'node_modules\@playwright\test'))) {
    throw 'Install frontend dependencies before running acceptance: cd frontend; npm ci'
}

$composeArgs = @('compose', '--project-directory', $labRoot, '--env-file', $envFile, '-f', $composeFile)
$settings = Get-Content -LiteralPath $envFile | ConvertFrom-StringData

$imageReferences = @()
for ($index = 0; $index -lt $fixtureTags.Count; $index++) {
    $fixtureTag = $fixtureTags[$index]
    $revision = $index + 1
    docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'build', '--pull', '--label', "deplj.acceptance.revision=$revision", '-t', $fixtureTag, '/opt/deplj/acceptance-fixture'))
    if ($LASTEXITCODE -ne 0) { throw "Fixture revision $revision did not build on the separate Docker daemon." }
    docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'push', $fixtureTag))
    if ($LASTEXITCODE -ne 0) { throw "Fixture revision $revision could not be pushed to the disposable registry." }
    $imageReference = (docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'image', 'inspect', $fixtureTag, '--format', '{{index .RepoDigests 0}}'))).Trim()
    if ($LASTEXITCODE -ne 0 -or $imageReference -notmatch '@sha256:[a-f0-9]{64}$') {
        throw "Fixture revision $revision did not produce an immutable repository digest: $imageReference"
    }
    $imageReferences += $imageReference
}

$remoteContainer = (docker @($composeArgs + @('ps', '-q', 'remote-docker'))).Trim()
if ($LASTEXITCODE -ne 0 -or -not $remoteContainer) { throw 'The separate Docker daemon container is not running.' }
$remoteAddress = (docker inspect $remoteContainer --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}').Trim()
if ($LASTEXITCODE -ne 0 -or $remoteAddress -notmatch '^\d{1,3}(\.\d{1,3}){3}$') {
    throw "Could not resolve the separate Docker daemon IPv4 address: $remoteAddress"
}

$env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://localhost:8084'
$env:DEPLJ_ACCEPTANCE_SETUP_TOKEN = $settings.DEPLJ_SETUP_TOKEN
$env:DEPLJ_ACCEPTANCE_CONTEXT = $contextName
$env:DEPLJ_ACCEPTANCE_ADDRESS = $remoteAddress
$env:DEPLJ_ACCEPTANCE_IMAGE = $imageReferences[0]
$env:DEPLJ_ACCEPTANCE_IMAGE_2 = $imageReferences[1]
$env:DEPLJ_ACCEPTANCE_IMAGE_3 = $imageReferences[2]
$env:DEPLJ_ACCEPTANCE_IMAGE_4 = $imageReferences[3]
$env:DEPLJ_ACCEPTANCE_USERNAME = $username
$env:DEPLJ_ACCEPTANCE_PASSWORD = $password
$env:DEPLJ_ACCEPTANCE_RUNTIME_SECRET = $runtimeSecret

Push-Location $frontendRoot
try {
    node e2e/live-remote-destination.mjs
    if ($LASTEXITCODE -ne 0) { throw 'The separate-daemon release lifecycle failed.' }
} finally {
    Pop-Location
}

if (-not $SkipRestart) {
    Push-Location $frontendRoot
    try {
        $leasedJson = (& node e2e/live-leased-restart-prepare.mjs | Out-String).Trim()
        if ($LASTEXITCODE -ne 0) { throw 'The leased-job restart candidate could not be prepared.' }
        $leased = $leasedJson | ConvertFrom-Json
        if (-not $leased.release_id -or -not $leased.job_id -or -not $leased.runtime_name) {
            throw "The leased-job preparation returned an incomplete result: $leasedJson"
        }
        $env:DEPLJ_ACCEPTANCE_LEASED_RELEASE = $leased.release_id
        $env:DEPLJ_ACCEPTANCE_LEASED_JOB = $leased.job_id
    } finally {
        Pop-Location
    }

    docker @($composeArgs + @('restart', 'deplj')) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The DEEPLOi control plane did not restart.' }
    $deadline = (Get-Date).AddMinutes(2)
    do {
        Start-Sleep -Seconds 3
        docker @($composeArgs + @('exec', '-T', 'deplj', 'curl', '--fail', '--silent', 'http://127.0.0.1:8080/health/ready')) 2>$null | Out-Null
        $ready = $LASTEXITCODE -eq 0
    } until ($ready -or (Get-Date) -gt $deadline)
    if (-not $ready) { throw 'DEEPLOi did not become ready after restart.' }

    # The abandoned worker lease is 30 seconds. Once it expires, the replacement
    # worker must reclaim the same durable job and converge on the same runtime.
    Start-Sleep -Seconds 35
    $resumedRuntimeIds = docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'ps', '-aq', '--filter', "label=deplj.release=$($leased.release_id)"))
    if ($LASTEXITCODE -ne 0) { throw 'The remote daemon could not be inspected after leased-job recovery.' }
    if (@($resumedRuntimeIds | Where-Object { $_.Trim() }).Count -ne 1) {
        throw "Leased-job recovery did not converge on exactly one runtime for release $($leased.release_id)."
    }

    Push-Location $frontendRoot
    try {
        node e2e/live-recovery.mjs
        if ($LASTEXITCODE -ne 0) { throw 'The post-restart recovery contract failed.' }
        node e2e/live-leased-restart-verify.mjs
        if ($LASTEXITCODE -ne 0) { throw 'The leased-job restart recovery contract failed.' }
    } finally {
        Pop-Location
    }
}

Push-Location $frontendRoot
try {
    node e2e/live-remote-lifecycle.mjs
    if ($LASTEXITCODE -ne 0) { throw 'The rollback, retention, cancellation, and cleanup contract failed.' }
} finally {
    Pop-Location
}

$defaultContext = (docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', 'context', 'show'))).Trim()
if ($LASTEXITCODE -ne 0 -or $defaultContext -ne 'default') {
    throw "The acceptance workflow changed the Docker CLI default context: $defaultContext"
}
$managedRuntimeIds = (docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'ps', '-aq', '--filter', 'label=deplj.managed=true')))
if ($LASTEXITCODE -ne 0) { throw 'The separate Docker daemon could not be inspected after cleanup.' }
if (@($managedRuntimeIds | Where-Object { $_.Trim() }).Count -ne 0) {
    throw 'Managed runtime containers remain on the separate Docker daemon after project cleanup.'
}
$controlPlaneLogs = docker @($composeArgs + @('logs', '--no-color', 'deplj')) 2>&1 | Out-String
if ($LASTEXITCODE -ne 0) { throw 'The DEEPLOi acceptance logs could not be inspected for setup-token leakage.' }
if ($controlPlaneLogs.Contains($settings.DEPLJ_SETUP_TOKEN)) {
    throw 'The first-run setup token leaked into control-plane logs.'
}

& (Join-Path $labRoot 'Invoke-BackupRestoreAcceptance.ps1')
if ($LASTEXITCODE -ne 0) { throw 'The clean backup and restore contract failed.' }

Write-Host ''
Write-Host 'Separate Linux Docker daemon acceptance passed.' -ForegroundColor Green
Write-Host "Context: $contextName"
Write-Host "Remote daemon address: $remoteAddress (private lab network only)"
Write-Host "Fixture revisions: $($imageReferences.Count) immutable digests"
Write-Host 'First-run claim isolation, runtime-secret redaction, clean backup/restore, release, logs, capacity, active and leased-job restart recovery, rollback, retention, queued/running cancellation, failed-readiness cleanup, port reuse, and destructive cleanup are verified.'
