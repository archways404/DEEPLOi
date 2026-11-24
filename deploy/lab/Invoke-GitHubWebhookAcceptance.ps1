$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSCommandPath))
$frontendRoot = Join-Path $repoRoot 'frontend'
$previousBaseUrl = $env:DEPLJ_ACCEPTANCE_BASE_URL
$previousContext = $env:DEPLJ_ACCEPTANCE_CONTEXT
$previousSourceSha = $env:DEPLJ_ACCEPTANCE_SOURCE_SHA

try {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084'
    $env:DEPLJ_ACCEPTANCE_CONTEXT = 'deplj-lab-remote'
    $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = '59de32fd44f50ba06926a43d90b567e33aa39236'
    Push-Location $frontendRoot
    try {
        npm run test:acceptance:webhook
        if ($LASTEXITCODE -ne 0) { throw "GitHub webhook acceptance exited with code $LASTEXITCODE" }
    }
    finally {
        Pop-Location
    }
}
finally {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = $previousBaseUrl
    $env:DEPLJ_ACCEPTANCE_CONTEXT = $previousContext
    $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = $previousSourceSha
}
