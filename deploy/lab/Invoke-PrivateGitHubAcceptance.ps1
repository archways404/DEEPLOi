$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSCommandPath))
if ([string]::IsNullOrWhiteSpace($env:DEPLJ_ACCEPTANCE_GITHUB_TOKEN)) {
    throw 'DEPLJ_ACCEPTANCE_GITHUB_TOKEN is required and must be supplied only in the current process environment.'
}
$savedBaseUrl = $env:DEPLJ_ACCEPTANCE_BASE_URL
$savedContext = $env:DEPLJ_ACCEPTANCE_CONTEXT
try {
    if ([string]::IsNullOrWhiteSpace($env:DEPLJ_ACCEPTANCE_BASE_URL)) { $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084' }
    if ([string]::IsNullOrWhiteSpace($env:DEPLJ_ACCEPTANCE_CONTEXT)) { $env:DEPLJ_ACCEPTANCE_CONTEXT = 'deplj-lab-remote' }
    Push-Location $repoRoot
    try {
        npm --prefix frontend run test:acceptance:private-github
        if ($LASTEXITCODE -ne 0) { throw "Private GitHub acceptance exited with code $LASTEXITCODE" }
    }
    finally { Pop-Location }
}
finally {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = $savedBaseUrl
    $env:DEPLJ_ACCEPTANCE_CONTEXT = $savedContext
    Remove-Item Env:DEPLJ_ACCEPTANCE_GITHUB_TOKEN -ErrorAction SilentlyContinue
}
