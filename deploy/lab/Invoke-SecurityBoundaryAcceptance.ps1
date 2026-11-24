$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSCommandPath))
$savedBaseUrl = $env:DEPLJ_ACCEPTANCE_BASE_URL

try {
    if ([string]::IsNullOrWhiteSpace($env:DEPLJ_ACCEPTANCE_BASE_URL)) {
        $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084'
    }
    Push-Location $repoRoot
    try {
        npm --prefix frontend run test:acceptance:security-boundary
        if ($LASTEXITCODE -ne 0) { throw "Security-boundary acceptance exited with code $LASTEXITCODE" }
    }
    finally {
        Pop-Location
    }
}
finally {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = $savedBaseUrl
}
