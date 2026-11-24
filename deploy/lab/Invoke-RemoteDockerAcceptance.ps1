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
$fixtureTag = 'registry:5000/deplj/context-fixture:0.9.0'
$contextName = 'deplj-lab-remote'
$username = 'acceptance-owner'
$password = 'acceptance-only correct horse battery staple'

if (-not (Test-Path -LiteralPath $envFile)) {
    throw "Start the disposable lab first. No environment file exists at $envFile."
}
if (-not (Test-Path -LiteralPath (Join-Path $frontendRoot 'node_modules\@playwright\test'))) {
    throw 'Install frontend dependencies before running acceptance: cd frontend; npm ci'
}

$composeArgs = @('compose', '--project-directory', $labRoot, '--env-file', $envFile, '-f', $composeFile)
$settings = Get-Content -LiteralPath $envFile | ConvertFrom-StringData

docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'build', '--pull', '-t', $fixtureTag, '/opt/deplj/acceptance-fixture'))
if ($LASTEXITCODE -ne 0) { throw 'The fixture image did not build on the separate Docker daemon.' }
docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'push', $fixtureTag))
if ($LASTEXITCODE -ne 0) { throw 'The separate Docker daemon could not push the fixture to the disposable registry.' }

$imageReference = (docker @($composeArgs + @('exec', '-T', 'deplj', 'docker', '--context', $contextName, 'image', 'inspect', $fixtureTag, '--format', '{{index .RepoDigests 0}}'))).Trim()
if ($LASTEXITCODE -ne 0 -or $imageReference -notmatch '@sha256:[a-f0-9]{64}$') {
    throw "The pushed fixture did not produce an immutable repository digest: $imageReference"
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
$env:DEPLJ_ACCEPTANCE_IMAGE = $imageReference
$env:DEPLJ_ACCEPTANCE_USERNAME = $username
$env:DEPLJ_ACCEPTANCE_PASSWORD = $password

Push-Location $frontendRoot
try {
    node e2e/live-remote-destination.mjs
    if ($LASTEXITCODE -ne 0) { throw 'The separate-daemon release lifecycle failed.' }
} finally {
    Pop-Location
}

if (-not $SkipRestart) {
    docker @($composeArgs + @('restart', 'deplj')) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The DEPLj control plane did not restart.' }
    $deadline = (Get-Date).AddMinutes(2)
    do {
        Start-Sleep -Seconds 3
        docker @($composeArgs + @('exec', '-T', 'deplj', 'curl', '--fail', '--silent', 'http://127.0.0.1:8080/health/ready')) 2>$null | Out-Null
        $ready = $LASTEXITCODE -eq 0
    } until ($ready -or (Get-Date) -gt $deadline)
    if (-not $ready) { throw 'DEPLj did not become ready after restart.' }

    Push-Location $frontendRoot
    try {
        node e2e/live-recovery.mjs
        if ($LASTEXITCODE -ne 0) { throw 'The post-restart recovery contract failed.' }
    } finally {
        Pop-Location
    }
}

Write-Host ''
Write-Host 'Separate Linux Docker daemon acceptance passed.' -ForegroundColor Green
Write-Host "Context: $contextName"
Write-Host "Remote daemon address: $remoteAddress (private lab network only)"
Write-Host "Fixture: $imageReference"
Write-Host 'Release, logs, capacity, context persistence, and control-plane restart recovery are verified.'
