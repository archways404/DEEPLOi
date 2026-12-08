$ErrorActionPreference = 'Stop'

$labRoot = Split-Path -Parent $PSCommandPath
$repoRoot = Split-Path -Parent (Split-Path -Parent $labRoot)
$frontendRoot = Join-Path $repoRoot 'frontend'
$composeFile = Join-Path $labRoot 'compose.yaml'
$envFile = Join-Path $labRoot '.lab.env'
$composeArgs = @('compose', '--project-directory', $labRoot, '--env-file', $envFile, '-f', $composeFile)
$fixturePath = '/tmp/deplj-compose-fixture'
$fixtureUrl = 'https://github.com/deplj-acceptance/compose-fixture.git'
$rewriteKey = "url.file://$fixturePath/.insteadOf"

if (-not (Test-Path -LiteralPath $envFile)) {
    throw 'The disposable lab is not initialized. Run .\deploy\lab\Start-DepljLab.ps1 first.'
}

try {
    docker @($composeArgs + @('exec', '-T', 'deplj', 'test', '-f', '/opt/deplj/compose-fixture/compose.yaml'))
    if ($LASTEXITCODE -ne 0) { throw 'The running lab does not include the Compose fixture. Re-run Start-DepljLab.ps1.' }

    docker @($composeArgs + @('exec', '-T', 'deplj', 'rm', '-rf', $fixturePath))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'mkdir', '-p', $fixturePath))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'cp', '-a', '/opt/deplj/compose-fixture/.', $fixturePath))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', '-C', $fixturePath, 'init', '-b', 'main')) | Out-Null
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', '-C', $fixturePath, 'config', 'user.name', 'DEEPLOi acceptance'))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', '-C', $fixturePath, 'config', 'user.email', 'acceptance@deplj.invalid'))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', '-C', $fixturePath, 'add', '.'))
    docker @($composeArgs + @('exec', '-T', '-e', 'GIT_AUTHOR_DATE=2026-11-24T00:00:00Z', '-e', 'GIT_COMMITTER_DATE=2026-11-24T00:00:00Z', 'deplj', 'git', '-C', $fixturePath, 'commit', '-m', 'DEEPLOi Compose acceptance fixture')) | Out-Null
    $sourceSha = (docker @($composeArgs + @('exec', '-T', 'deplj', 'git', '-C', $fixturePath, 'rev-parse', 'HEAD'))).Trim()
    if ($sourceSha -notmatch '^[a-f0-9]{40}$') { throw 'The Compose fixture did not produce an immutable Git commit.' }

    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', 'config', '--global', 'protocol.file.allow', 'always'))
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', 'config', '--global', $rewriteKey, $fixtureUrl))

    $previousBaseUrl = $env:DEPLJ_ACCEPTANCE_BASE_URL
    $previousContext = $env:DEPLJ_ACCEPTANCE_CONTEXT
    $previousSourceSha = $env:DEPLJ_ACCEPTANCE_SOURCE_SHA
    try {
        $env:DEPLJ_ACCEPTANCE_BASE_URL = 'http://127.0.0.1:8084'
        $env:DEPLJ_ACCEPTANCE_CONTEXT = 'deplj-lab-remote'
        $env:DEPLJ_ACCEPTANCE_SOURCE_SHA = $sourceSha
        Push-Location $frontendRoot
        try {
            npm run test:acceptance:compose
            if ($LASTEXITCODE -ne 0) { throw "Compose acceptance exited with code $LASTEXITCODE" }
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
}
finally {
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', 'config', '--global', '--unset-all', $rewriteKey)) 2>$null | Out-Null
    docker @($composeArgs + @('exec', '-T', 'deplj', 'git', 'config', '--global', '--unset-all', 'protocol.file.allow')) 2>$null | Out-Null
    docker @($composeArgs + @('exec', '-T', 'deplj', 'rm', '-rf', $fixturePath)) 2>$null | Out-Null
}
