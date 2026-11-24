$ErrorActionPreference = 'Stop'

$repositoryRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$frontend = Join-Path $repositoryRoot 'frontend'
$variables = @(
    'DEPLJ_ACCEPTANCE_BASE_URL',
    'DEPLJ_ACCEPTANCE_CONTEXT',
    'DEPLJ_ACCEPTANCE_SOURCE_SHA'
)
$previous = @{}
foreach ($name in $variables) {
    $previous[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

try {
    $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084'
    $env:DEPLJ_ACCEPTANCE_CONTEXT = 'deplj-lab-remote'
    $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = '59de32fd44f50ba06926a43d90b567e33aa39236'
    Push-Location $frontend
    try {
        npm run test:acceptance:public-dockerfile
        if ($LASTEXITCODE -ne 0) {
            throw "Public Dockerfile acceptance exited with code $LASTEXITCODE"
        }
    }
    finally {
        Pop-Location
    }
}
finally {
    foreach ($name in $variables) {
        [Environment]::SetEnvironmentVariable($name, $previous[$name], 'Process')
    }
}
